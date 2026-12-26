use crate::core::paths::ConsoleTier;
use crate::core::prefs::{LauncherPrefs, SavedGraphicsPreset};
use crate::native_ui::bridge::RpcResponseMsg;
use crate::native_ui::state::{
    DiffConfirmContext, DiffConfirmRequest, DirtyDraft, Route, SharedAppState,
};
use crate::native_ui::theme;
use crate::native_ui::views::LauncherView;
use crate::native_ui::widgets::{self, BadgeTone};
use crate::services::graphics::schema::{ApplyWhen, NATIVE_16_9_RESOLUTIONS};
use egui::{
    Align2, Color32, ComboBox, CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, TextEdit,
    Ui, Vec2,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

// ── Typed Schema & State Deserialization (Matches src/services/graphics/*) ──

#[derive(Debug, Clone, Deserialize)]
struct SchemaSetting {
    key: String,
    #[serde(default)]
    section: String,
    #[serde(default)]
    group: String,
    label: String,
    about: String,
    #[serde(default)]
    choices: Vec<String>,
    #[serde(default)]
    default_display: String,
    when: ApplyWhen,
    #[serde(default)]
    when_detail: Option<String>,
    #[serde(default)]
    env_var: Option<String>,
    #[serde(default)]
    idle: bool,
    #[serde(default)]
    dualsense: bool,
    #[serde(default)]
    no_reader: bool,
    #[serde(default)]
    warning: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct SchemaEnvVar {
    var: String,
    group: String,
    label: String,
    about: String,
    baseline: String,
    #[serde(default)]
    choices: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct DlssDllStatus {
    #[serde(default)]
    dlss: bool,
    #[serde(default)]
    dlssd: bool,
    #[serde(default)]
    streamline: bool,
    #[serde(default)]
    dlssnr: bool,
    #[serde(default)]
    latewarp: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct CrashMarkerInfo {
    id: String,
    name: String,
    #[serde(default)]
    detail: String,
}

#[derive(Debug, Clone, Default)]
struct GraphicsDiskState {
    settings_ini_path: String,
    settings_ini_exists: bool,
    values: BTreeMap<String, String>,
    raw_values: BTreeMap<String, String>,
    modified_count: usize,
    rays: String,
    dlss_preset: String,
    rr_preset: String,
    dlss_dlls: DlssDllStatus,
    vise_fg_conflict: bool,
    crash_markers: Vec<CrashMarkerInfo>,
    lost_with: Option<String>,
    env_locked: BTreeMap<String, String>,
    env_overrides: BTreeMap<String, String>,
    lock_larp_rr_env: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GraphicsSubTab {
    Display,
    Upscaling,
    Camera,
    Textures,
    Engine,
    LaunchEnv,
}

impl GraphicsSubTab {
    const ALL: &'static [GraphicsSubTab] = &[
        GraphicsSubTab::Display,
        GraphicsSubTab::Upscaling,
        GraphicsSubTab::Camera,
        GraphicsSubTab::Textures,
        GraphicsSubTab::Engine,
        GraphicsSubTab::LaunchEnv,
    ];

    fn label(self) -> &'static str {
        match self {
            GraphicsSubTab::Display => "Display & HDR",
            GraphicsSubTab::Upscaling => "Upscaling & DLSS",
            GraphicsSubTab::Camera => "Camera & Post-FX",
            GraphicsSubTab::Textures => "Textures & Shadows",
            GraphicsSubTab::Engine => "Engine Quality & RT",
            GraphicsSubTab::LaunchEnv => "Launch Env (LARP_*)",
        }
    }

    fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "display" | "hdr" | "monitors" | "monitor" => Some(GraphicsSubTab::Display),
            "upscaling" | "dlss" | "fg" => Some(GraphicsSubTab::Upscaling),
            "camera" | "postfx" | "world" => Some(GraphicsSubTab::Camera),
            "textures" | "shadows" => Some(GraphicsSubTab::Textures),
            "engine" | "rt" | "untested" => Some(GraphicsSubTab::Engine),
            "env" | "launch_env" | "advanced" => Some(GraphicsSubTab::LaunchEnv),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EngineAccordion {
    RtBvh,
    CoreQuality,
    ShadowTuning,
    StreamingGpu,
    LodMatrix,
}

impl EngineAccordion {
    const ALL: &'static [EngineAccordion] = &[
        EngineAccordion::RtBvh,
        EngineAccordion::CoreQuality,
        EngineAccordion::ShadowTuning,
        EngineAccordion::StreamingGpu,
        EngineAccordion::LodMatrix,
    ];

    fn title(self) -> &'static str {
        match self {
            EngineAccordion::RtBvh => "Ray Tracing & BVH",
            EngineAccordion::CoreQuality => "Core Engine Quality",
            EngineAccordion::ShadowTuning => "Shadow Fine-Tuning",
            EngineAccordion::StreamingGpu => "Streaming, GPU Features & Misc",
            EngineAccordion::LodMatrix => "LOD & Texture Distance Scales (15-Key Matrix)",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            EngineAccordion::RtBvh => {
                "Global illumination, RT reflections, mirrors, BVH arena, and ray-traced shadows."
            }
            EngineAccordion::CoreQuality => {
                "Lighting, volumetrics, water simulation, tessellation, hair/fur, foliage, and materials."
            }
            EngineAccordion::ShadowTuning => {
                "Sun/local shadow cascades, grass/particle/long shadows, and screen-space shadow quality."
            }
            EngineAccordion::StreamingGpu => {
                "Async compute, transfer queues, VRS, texture streamer caps, and legacy fields."
            }
            EngineAccordion::LodMatrix => {
                "Per-category distance multipliers (overridden by Draw Scale only when left at default)."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingConfirm {
    ResetDefaults,
    ApplyPreset,
    DeletePreset,
}

const DLSS_PRESET_LABELS: &[(&str, &str)] = &[
    ("a", "Auto (K: DLAA-Bal / M: Perf / L: UPerf)"),
    ("j", "Preset J (Transformer v1)"),
    ("k", "Preset K (Transformer v2)"),
    ("l", "Preset L (Ultra Performance)"),
    ("m", "Preset M (Performance)"),
];

const RR_PRESET_LABELS: &[(&str, &str)] = &[
    ("a", "Auto (Preset F)"),
    ("d", "Preset D"),
    ("e", "Preset E"),
    ("f", "Preset F (Default)"),
];

const STABILITY_GUARD_ENVS: &[(&str, &str, &str, &str)] = &[
    (
        "LARP_WEATHER_FIX",
        "Weather Transition Fix",
        "Prevents weather transition crashes (PLAY.cmd sets 1).",
        "1",
    ),
    (
        "LARP_RAIN_FIX",
        "Rain Shader Fix",
        "Fixes rain particle rendering on PC D3D12 (PLAY.cmd sets 1).",
        "1",
    ),
    (
        "LARP_PARACHUTE_GUARD",
        "Parachute Crash Guard",
        "Guards parachute skeleton state corruption (PLAY.cmd sets 1).",
        "1",
    ),
    (
        "LARP_SCRIPT_GUARD",
        "Script Thread Guard",
        "Guards invalid native script pointer dereferences.",
        "1",
    ),
    (
        "LARP_RECORD_GUARD",
        "Command Record Guard",
        "Guards command-list recording race conditions.",
        "1",
    ),
    (
        "LARP_INSTANCE_LIST_GUARD",
        "Instance List Guard",
        "Guards scene instance list overflow.",
        "1",
    ),
    (
        "LARP_WATER_DISTURBER_ORDER",
        "Water Disturber Ordering",
        "Enforces deterministic water disturber barrier ordering.",
        "1",
    ),
];

// ── GraphicsView State ──────────────────────────────────────────────────────

pub struct GraphicsView {
    // Hydrated data
    schema: Vec<SchemaSetting>,
    advanced_env: Vec<SchemaEnvVar>,
    disk: GraphicsDiskState,
    presets: Vec<SavedGraphicsPreset>,
    schema_loaded: bool,
    state_loaded: bool,
    loading: bool,
    load_error: Option<String>,
    last_loaded_tier: Option<ConsoleTier>,

    // Navigation & filters
    active_tab: GraphicsSubTab,
    search_query: String,
    modified_only: bool,
    open_accordions: BTreeSet<EngineAccordion>,
    selected_preset_id: String,

    // Pending unsaved drafts (keyed cleanly per active console tier)
    draft_tier: ConsoleTier,
    draft_settings: BTreeMap<String, String>,
    draft_dlss_preset: Option<String>,
    draft_rr_preset: Option<String>,
    draft_env_overrides: BTreeMap<String, String>,
    draft_lock_larp_rr: Option<bool>,

    // Small native sub-modals
    save_preset_modal_open: bool,
    save_preset_name: String,
    confirm_action: Option<PendingConfirm>,
}

impl Default for GraphicsView {
    fn default() -> Self {
        let mut open_accordions = BTreeSet::new();
        open_accordions.insert(EngineAccordion::RtBvh);
        Self {
            schema: Vec::new(),
            advanced_env: Vec::new(),
            disk: GraphicsDiskState::default(),
            presets: Vec::new(),
            schema_loaded: false,
            state_loaded: false,
            loading: true,
            load_error: None,
            last_loaded_tier: None,
            active_tab: GraphicsSubTab::Display,
            search_query: String::new(),
            modified_only: false,
            open_accordions,
            selected_preset_id: String::new(),
            draft_tier: ConsoleTier::SeriesX,
            draft_settings: BTreeMap::new(),
            draft_dlss_preset: None,
            draft_rr_preset: None,
            draft_env_overrides: BTreeMap::new(),
            draft_lock_larp_rr: None,
            save_preset_modal_open: false,
            save_preset_name: String::new(),
            confirm_action: None,
        }
    }
}

impl GraphicsView {
    fn request_reload(&mut self, state: &SharedAppState, include_schema: bool) {
        self.loading = true;
        self.load_error = None;
        self.last_loaded_tier = Some(state.console_tier);
        if include_schema || !self.schema_loaded {
            state.rpc.call("gfx:schema", "graphics:get_schema", json!({}));
        }
        state.rpc.call(
            "gfx:state",
            "graphics:get_state",
            json!({ "console": state.console_tier.as_str() }),
        );
        state
            .rpc
            .call("gfx:presets", "graphics:list_presets", json!({}));
        state.rpc.call("gfx:prefs", "app:get_prefs", json!({}));
        state.refresh_monitors();
    }

    fn classify_tab(s: &SchemaSetting) -> GraphicsSubTab {
        match s.group.as_str() {
            "display" | "hdr" => GraphicsSubTab::Display,
            "upscaling" | "framegen" => GraphicsSubTab::Upscaling,
            "camera" | "postfx" | "world" | "overlay" => GraphicsSubTab::Camera,
            "textures_shadows" => GraphicsSubTab::Textures,
            _ => match s.key.as_str() {
                "resolution" | "display_mode" | "output_size" | "live_vsync" | "frame_rate"
                | "hdr" | "hdr_max_nits" | "hdr_paper_white" | "hdr_shadows"
                | "hdr_highlights" => GraphicsSubTab::Display,
                "upscaler" | "upscaler_mode" | "upscaler_sharpening" | "upscaler_sharpener"
                | "ray_reconstruction" | "neural_rendering" | "neural_rendering_scale"
                | "frame_generation" | "stay_under_screen" | "reflex" | "frame_warp" => {
                    GraphicsSubTab::Upscaling
                }
                "sharper_textures" | "texture_detail" | "sun_shadow_sharpness"
                | "shadow_soft_shadows" => GraphicsSubTab::Textures,
                _ if s.section == "picture" => GraphicsSubTab::Camera,
                _ => GraphicsSubTab::Engine,
            },
        }
    }

    fn classify_engine_accordion(s: &SchemaSetting) -> EngineAccordion {
        match s.key.as_str() {
            "bvh_quality"
            | "global_illumination_quality"
            | "reflection_quality"
            | "mirror_quality"
            | "rt_directional_shadows"
            | "rt_local_shadows"
            | "rt_dynamic_shadows"
            | "rt_lod_light_shadows" => EngineAccordion::RtBvh,
            "directional_shadow_quality"
            | "local_shadow_quality"
            | "shadow_alpha_shadow_quality"
            | "shadow_alpha_tinted_shadows"
            | "shadow_grass_shadows"
            | "shadow_long_shadows"
            | "shadow_particle_shadows"
            | "directional_screen_space_shadow_quality"
            | "world_height_shadow_quality" => EngineAccordion::ShadowTuning,
            "grass_lod"
            | "lod_scale"
            | "tex_lod_scale_global"
            | "tex_lod_scale_mat_high"
            | "tex_lod_scale_mat_med"
            | "tex_lod_scale_mat_low"
            | "tex_lod_scale_buildings"
            | "tex_lod_scale_objects"
            | "tex_lod_scale_hd"
            | "tex_lod_scale_orphan_hd"
            | "tex_lod_scale_lod"
            | "tex_lod_scale_slod1"
            | "tex_lod_scale_slod2"
            | "tex_lod_scale_slod3"
            | "tex_lod_scale_slod4" => EngineAccordion::LodMatrix,
            "async_compute_enabled"
            | "transfer_queues_enabled"
            | "vrs_enabled"
            | "map_msaa"
            | "damage_models_enabled"
            | "texture_streaming_quality"
            | "ped_max_texture_quality"
            | "ped_prop_max_texture_quality"
            | "vehicle_max_texture_quality"
            | "weapon_max_texture_quality"
            | "max_tex_upgrades_per_frame"
            | "manual_mip_bias"
            | "ssro_sample_count"
            | "decoration_resolution_shift"
            | "small_cull_threshold"
            | "vehicle_lod_bias"
            | "vehicle_hd_count"
            | "lens_flares_screen_res_div_exponent"
            | "texture_quality"
            | "desired_fps"
            | "graphics_quality_preset"
            | "sharpen_intensity" => EngineAccordion::StreamingGpu,
            _ => match s.group.as_str() {
                "engine_rt" => EngineAccordion::RtBvh,
                "engine_shadows" => EngineAccordion::ShadowTuning,
                "engine_lod" => EngineAccordion::LodMatrix,
                "engine_streaming" => EngineAccordion::StreamingGpu,
                _ => EngineAccordion::CoreQuality,
            },
        }
    }

    fn is_ultrawide_resolution(res: &str) -> bool {
        !res.eq_ignore_ascii_case("default")
            && !res.is_empty()
            && !NATIVE_16_9_RESOLUTIONS
                .iter()
                .any(|&n| n.eq_ignore_ascii_case(res))
    }

    fn disk_value(&self, key: &str) -> &str {
        self.disk
            .values
            .get(key)
            .map(String::as_str)
            .unwrap_or("default")
    }

    fn effective_value(&self, key: &str) -> String {
        if let Some(v) = self.draft_settings.get(key) {
            v.clone()
        } else {
            self.disk_value(key).to_string()
        }
    }

    fn effective_dlss_preset(&self) -> String {
        self.draft_dlss_preset
            .clone()
            .unwrap_or_else(|| self.disk.dlss_preset.clone())
    }

    fn effective_rr_preset(&self) -> String {
        self.draft_rr_preset
            .clone()
            .unwrap_or_else(|| self.disk.rr_preset.clone())
    }

    fn effective_rays(&self) -> &'static str {
        if self.effective_value("ray_reconstruction").eq_ignore_ascii_case("on") {
            "y"
        } else if self.draft_settings.contains_key("ray_reconstruction") {
            "n"
        } else if self.disk.rays.eq_ignore_ascii_case("y") {
            "y"
        } else {
            "n"
        }
    }

    fn effective_env(&self, var: &str) -> String {
        if let Some(v) = self.draft_env_overrides.get(var) {
            v.clone()
        } else {
            self.disk
                .env_overrides
                .get(var)
                .cloned()
                .unwrap_or_default()
        }
    }

    fn effective_lock_larp_rr(&self) -> bool {
        self.draft_lock_larp_rr.unwrap_or(self.disk.lock_larp_rr_env)
    }

    fn is_key_dirty(&self, key: &str) -> bool {
        self.draft_settings
            .get(key)
            .is_some_and(|v| !v.eq_ignore_ascii_case(self.disk_value(key)))
    }

    fn is_key_modified(&self, key: &str) -> bool {
        let v = self.effective_value(key);
        !v.is_empty() && !v.eq_ignore_ascii_case("default")
    }

    fn set_setting_draft(&mut self, key: &str, next: String, state: &mut SharedAppState) {
        self.draft_tier = state.console_tier;
        if next.eq_ignore_ascii_case(self.disk_value(key)) {
            self.draft_settings.remove(key);
        } else {
            self.draft_settings.insert(key.to_string(), next);
        }
        self.sync_dirty(state);
    }

    fn set_dlss_preset_draft(&mut self, next: String, state: &mut SharedAppState) {
        self.draft_tier = state.console_tier;
        if next.eq_ignore_ascii_case(&self.disk.dlss_preset) {
            self.draft_dlss_preset = None;
        } else {
            self.draft_dlss_preset = Some(next);
        }
        self.sync_dirty(state);
    }

    fn set_rr_preset_draft(&mut self, next: String, state: &mut SharedAppState) {
        self.draft_tier = state.console_tier;
        if next.eq_ignore_ascii_case(&self.disk.rr_preset) {
            self.draft_rr_preset = None;
        } else {
            self.draft_rr_preset = Some(next);
        }
        self.sync_dirty(state);
    }

    fn set_env_draft(&mut self, var: &str, next: String, state: &mut SharedAppState) {
        let trimmed = next.trim().to_string();
        let disk_val = self
            .disk
            .env_overrides
            .get(var)
            .map(String::as_str)
            .unwrap_or("");
        if trimmed == disk_val {
            self.draft_env_overrides.remove(var);
        } else {
            self.draft_env_overrides.insert(var.to_string(), trimmed);
        }
        self.sync_dirty(state);
    }

    fn set_lock_larp_rr_draft(&mut self, checked: bool, state: &mut SharedAppState) {
        if checked == self.disk.lock_larp_rr_env {
            self.draft_lock_larp_rr = None;
        } else {
            self.draft_lock_larp_rr = Some(checked);
        }
        self.sync_dirty(state);
    }

    fn dirty_summary_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for (k, v) in &self.draft_settings {
            let from = self.disk_value(k);
            if v.eq_ignore_ascii_case(from) {
                continue;
            }
            let sec = self
                .schema
                .iter()
                .find(|s| s.key == *k)
                .map(|s| s.section.as_str())
                .unwrap_or("picture");
            lines.push(format!("settings.ini [{sec}] {k}: {from} -> {v}"));
            if k == "ray_reconstruction" {
                let next_rays = if v.eq_ignore_ascii_case("on") { "y" } else { "n" };
                if next_rays != self.disk.rays {
                    lines.push(format!("rays.txt: {} -> {next_rays} (synced)", self.disk.rays));
                }
            }
        }
        if let Some(ref p) = self.draft_dlss_preset {
            if !p.eq_ignore_ascii_case(&self.disk.dlss_preset) {
                lines.push(format!("dlss-preset.txt: {} -> {p}", self.disk.dlss_preset));
            }
        }
        if let Some(ref p) = self.draft_rr_preset {
            if !p.eq_ignore_ascii_case(&self.disk.rr_preset) {
                lines.push(format!("rr-preset.txt: {} -> {p}", self.disk.rr_preset));
            }
        }
        for (var, val) in &self.draft_env_overrides {
            let from = self
                .disk
                .env_overrides
                .get(var)
                .map(String::as_str)
                .unwrap_or("(baseline)");
            let to = if val.is_empty() { "(baseline)" } else { val.as_str() };
            lines.push(format!("launcher-prefs.json env {var}: {from} -> {to}"));
        }
        if let Some(lock) = self.draft_lock_larp_rr {
            if lock != self.disk.lock_larp_rr_env {
                lines.push(format!(
                    "launcher-prefs.json lock_larp_rr_env: {} -> {lock}",
                    self.disk.lock_larp_rr_env
                ));
            }
        }
        lines
    }

    fn sync_dirty(&self, state: &mut SharedAppState) {
        let lines = self.dirty_summary_lines();
        if lines.is_empty() {
            state.set_dirty(Route::Graphics, None);
        } else {
            state.set_dirty(
                Route::Graphics,
                Some(DirtyDraft {
                    view: Route::Graphics,
                    label: format!("Graphics Studio ({})", state.console_tier.display_name()),
                    count: lines.len(),
                    summary_lines: lines,
                }),
            );
        }
    }

    fn has_dirty_in_tab(&self, tab: GraphicsSubTab) -> bool {
        match tab {
            GraphicsSubTab::LaunchEnv => {
                !self.draft_env_overrides.is_empty() || self.draft_lock_larp_rr.is_some()
            }
            GraphicsSubTab::Upscaling => {
                self.draft_dlss_preset.is_some()
                    || self.draft_rr_preset.is_some()
                    || self.schema.iter().any(|s| {
                        !s.idle
                            && !s.dualsense
                            && Self::classify_tab(s) == tab
                            && self.is_key_dirty(&s.key)
                    })
            }
            _ => self.schema.iter().any(|s| {
                !s.idle
                    && !s.dualsense
                    && Self::classify_tab(s) == tab
                    && self.is_key_dirty(&s.key)
            }),
        }
    }

    fn matches_setting_filter(&self, s: &SchemaSetting) -> bool {
        if self.modified_only && !self.is_key_modified(&s.key) && !self.is_key_dirty(&s.key) {
            return false;
        }
        let q = self.search_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return true;
        }
        s.key.to_ascii_lowercase().contains(&q)
            || s.label.to_ascii_lowercase().contains(&q)
            || s.about.to_ascii_lowercase().contains(&q)
            || s.env_var
                .as_deref()
                .is_some_and(|e| e.to_ascii_lowercase().contains(&q))
    }

    fn matches_env_filter(&self, var: &str, label: &str, about: &str) -> bool {
        let eff = self.effective_env(var);
        let dirty = self.draft_env_overrides.contains_key(var);
        if self.modified_only && eff.is_empty() && !dirty {
            return false;
        }
        let q = self.search_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return true;
        }
        var.to_ascii_lowercase().contains(&q)
            || label.to_ascii_lowercase().contains(&q)
            || about.to_ascii_lowercase().contains(&q)
    }

    fn parse_disk_state(val: &Value, fallback_tier: ConsoleTier) -> GraphicsDiskState {
        let tier = val
            .get("console")
            .and_then(|v| v.as_str())
            .and_then(ConsoleTier::from_str_opt)
            .unwrap_or(fallback_tier);

        let parse_map = |field: &str| -> BTreeMap<String, String> {
            val.get(field)
                .and_then(|v| v.as_object())
                .map(|obj| {
                    obj.iter()
                        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                        .collect()
                })
                .unwrap_or_default()
        };

        let root_txt = val.get("root_txt");
        let rays = root_txt
            .and_then(|r| r.get("rays"))
            .and_then(|v| v.as_str())
            .unwrap_or("n")
            .to_string();
        let dlss_preset = root_txt
            .and_then(|r| r.get("dlss_preset"))
            .and_then(|v| v.as_str())
            .unwrap_or("a")
            .to_string();
        let rr_preset = root_txt
            .and_then(|r| r.get("rr_preset"))
            .and_then(|v| v.as_str())
            .unwrap_or("a")
            .to_string();

        let dlss_dlls = val
            .get("dlss_dlls")
            .and_then(|v| serde_json::from_value::<DlssDllStatus>(v.clone()).ok())
            .unwrap_or_default();

        let crash_markers = val
            .get("crash_markers")
            .and_then(|v| serde_json::from_value::<Vec<CrashMarkerInfo>>(v.clone()).ok())
            .unwrap_or_default();

        GraphicsDiskState {
            settings_ini_path: val
                .get("settings_ini_path")
                .and_then(|v| v.as_str())
                .unwrap_or(if tier == ConsoleTier::SeriesS {
                    "data-series-s\\7952987A\\settings.ini"
                } else {
                    "data\\7952987A\\settings.ini"
                })
                .to_string(),
            settings_ini_exists: val
                .get("settings_ini_exists")
                .and_then(|v| v.as_bool())
                .unwrap_or(tier == ConsoleTier::SeriesX),
            values: parse_map("values"),
            raw_values: parse_map("raw_values"),
            modified_count: val
                .get("modified_count")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize,
            rays,
            dlss_preset,
            rr_preset,
            dlss_dlls,
            vise_fg_conflict: val
                .get("vise_fg_conflict")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            crash_markers,
            lost_with: val
                .get("lost_with")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            env_locked: parse_map("env_locked"),
            env_overrides: parse_map("env_overrides"),
            lock_larp_rr_env: val
                .get("lock_larp_rr_env")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        }
    }

    // ── Rendering Sections ──────────────────────────────────────────────────

    fn render_header_and_toolbar(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let locked = state.is_game_running();
        let tier = state.console_tier;

        // Top View Header
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new("Graphics Studio")
                        .font(theme::font_display(21.0))
                        .color(theme::TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new(
                        "Edits write settings.ini for next launch; badges show live in-game F10 apply behavior.",
                    )
                    .font(theme::font_body(12.0))
                    .color(theme::TEXT_MUTED),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::ghost_button(ui, "Refresh").clicked() {
                    self.request_reload(state, false);
                }
                if widgets::accent_button(ui, "Rebuild Shaders", BadgeTone::Pink)
                    .on_hover_text(
                        "Open Shader Rebuild Studio (recompile render.pack or clear PSO pipeline cache)",
                    )
                    .clicked()
                {
                    state.open_shader_rebuild();
                }
                let tier_tone = if tier == ConsoleTier::SeriesS {
                    BadgeTone::Gold
                } else {
                    BadgeTone::Teal
                };
                widgets::pill_badge(
                    ui,
                    &format!("Editing: {}", tier.display_name()),
                    tier_tone,
                );
            });
        });

        ui.add_space(6.0);

        // Sticky Control Bar Card
        let dirty_count = self.dirty_summary_lines().len();
        let modified_total = self
            .schema
            .iter()
            .filter(|s| !s.idle && !s.dualsense && self.is_key_modified(&s.key))
            .count();

        widgets::surface_card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;

            // Row 1: Console Switcher + Search + Modified Only + Review Diff / Save
            ui.horizontal_wrapped(|ui| {
                let mut selected_tier = tier;
                if widgets::segmented_control(
                    ui,
                    &mut selected_tier,
                    &[
                        (ConsoleTier::SeriesX, "Series X"),
                        (ConsoleTier::SeriesS, "Series S"),
                    ],
                    !locked,
                ) && selected_tier != tier
                {
                    // Discard active tier settings draft if switching console to avoid cross-console bleed
                    self.draft_settings.clear();
                    self.draft_dlss_preset = None;
                    self.draft_rr_preset = None;
                    self.sync_dirty(state);
                    state.rpc.call(
                        "gfx:set_console",
                        "launch:set_console_tier",
                        json!({ "console": selected_tier.as_str() }),
                    );
                }

                ui.add_space(4.0);

                // Search Box
                let search_edit = TextEdit::singleline(&mut self.search_query)
                    .hint_text("Search 126 settings, INI keys, or LARP_* vars...")
                    .desired_width(250.0);
                ui.add(search_edit);
                if !self.search_query.is_empty() && widgets::ghost_button(ui, "Clear").clicked() {
                    self.search_query.clear();
                }

                // Modified Only Toggle Pill
                let mod_tone = if self.modified_only {
                    BadgeTone::Pink
                } else {
                    BadgeTone::Neutral
                };
                if widgets::accent_button(
                    ui,
                    &format!("Modified Only ({modified_total})"),
                    mod_tone,
                )
                .clicked()
                {
                    self.modified_only = !self.modified_only;
                }

                if dirty_count > 0 {
                    if widgets::gradient_cta_button(
                        ui,
                        &format!("Review Diff & Save ({dirty_count})"),
                        None,
                        Vec2::new(192.0, 30.0),
                        !locked,
                    )
                    .clicked()
                    {
                        state.diff_confirm = Some(DiffConfirmRequest {
                            context: DiffConfirmContext::ViewChanges,
                        });
                    }
                    if widgets::ghost_button(ui, "Discard").clicked() {
                        self.discard_draft(state);
                    }
                }
            });

            // Row 2: Preset Snapshots + Reset Defaults + File Target / Legend
            ui.horizontal_wrapped(|ui| {
                let selected_label = self
                    .presets
                    .iter()
                    .find(|p| p.id == self.selected_preset_id)
                    .map(|p| format!("{} [{}]", p.name, p.console.as_str().to_ascii_uppercase()))
                    .unwrap_or_else(|| {
                        if self.presets.is_empty() {
                            "No Snapshots Saved".to_string()
                        } else {
                            format!("Snapshots ({})...", self.presets.len())
                        }
                    });

                ui.add_enabled_ui(!locked && !self.presets.is_empty(), |ui| {
                    ComboBox::from_id_salt("gfx_preset_combo")
                        .width(190.0)
                        .selected_text(selected_label)
                        .show_ui(ui, |ui| {
                            for p in &self.presets {
                                let lbl = format!(
                                    "{} [{}]",
                                    p.name,
                                    p.console.as_str().to_ascii_uppercase()
                                );
                                ui.selectable_value(&mut self.selected_preset_id, p.id.clone(), lbl);
                            }
                        });
                });

                let has_preset = !self.selected_preset_id.is_empty()
                    && self.presets.iter().any(|p| p.id == self.selected_preset_id);

                if ui
                    .add_enabled(
                        !locked && has_preset,
                        egui::Button::new(
                            RichText::new("Apply")
                                .font(theme::font_semibold(12.0))
                                .color(theme::ACCENT_TEAL),
                        )
                        .fill(BadgeTone::Teal.fill())
                        .stroke(Stroke::new(1.0, BadgeTone::Teal.border()))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    self.confirm_action = Some(PendingConfirm::ApplyPreset);
                }

                if ui
                    .add_enabled(
                        !locked,
                        egui::Button::new(
                            RichText::new("Save As...")
                                .font(theme::font_semibold(12.0))
                                .color(theme::TEXT_PRIMARY),
                        )
                        .fill(theme::BG_SURFACE_2)
                        .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    self.save_preset_name.clear();
                    self.save_preset_modal_open = true;
                }

                if has_preset
                    && ui
                        .add_enabled(
                            !locked,
                            egui::Button::new(
                                RichText::new("Delete")
                                    .font(theme::font_semibold(12.0))
                                    .color(theme::ACCENT_CRIMSON),
                            )
                            .fill(BadgeTone::Crimson.fill())
                            .stroke(Stroke::new(1.0, BadgeTone::Crimson.border()))
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                {
                    self.confirm_action = Some(PendingConfirm::DeletePreset);
                }

                if ui
                    .add_enabled(
                        !locked,
                        egui::Button::new(
                            RichText::new("Reset Defaults")
                                .font(theme::font_body(12.0))
                                .color(theme::TEXT_SECONDARY),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    self.confirm_action = Some(PendingConfirm::ResetDefaults);
                }

                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("Target: {}", self.disk.settings_ini_path))
                        .font(theme::font_mono(11.0))
                        .color(theme::TEXT_MUTED),
                );
            });

            // Row 3: F10 Apply-Timing Legend
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("F10 apply timing:")
                        .font(theme::font_body(11.5))
                        .color(theme::TEXT_MUTED),
                );
                widgets::pill_badge(ui, "Live in F10", BadgeTone::Teal);
                widgets::pill_badge(ui, "Reset Pipeline", BadgeTone::Violet);
                widgets::pill_badge(ui, "Restart Required", BadgeTone::Gold);
                widgets::pill_badge(ui, "Start-to-Enable", BadgeTone::Pink);
                widgets::pill_badge(ui, "Env Locked", BadgeTone::Gold);
            });
        });

        ui.add_space(6.0);

        // 6 Clean Wrapping Sub-Tabs (Zero horizontal clipping at 1280x800!)
        let searching = !self.search_query.trim().is_empty();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for &tab in GraphicsSubTab::ALL {
                let count = self.count_for_tab(tab);
                let is_active = !searching && self.active_tab == tab;
                let has_dirty = self.has_dirty_in_tab(tab);
                let label = if has_dirty {
                    format!("{} ({}) *", tab.label(), count)
                } else {
                    format!("{} ({})", tab.label(), count)
                };
                let fill = if is_active {
                    theme::with_alpha(theme::ACCENT_PINK, 48)
                } else {
                    theme::BG_SURFACE_1
                };
                let stroke = if is_active {
                    Stroke::new(1.2, theme::ACCENT_PINK)
                } else {
                    Stroke::new(1.0, theme::BORDER_SUBTLE)
                };
                let text_col = if is_active {
                    theme::TEXT_PRIMARY
                } else {
                    theme::TEXT_SECONDARY
                };
                let btn = egui::Button::new(
                    RichText::new(label)
                        .font(theme::font_semibold(12.0))
                        .color(text_col),
                )
                .fill(fill)
                .stroke(stroke)
                .corner_radius(CornerRadius::same(8));
                if ui.add(btn).clicked() {
                    self.search_query.clear();
                    self.active_tab = tab;
                }
            }
        });
    }

    fn count_for_tab(&self, tab: GraphicsSubTab) -> usize {
        if tab == GraphicsSubTab::LaunchEnv {
            return self.advanced_env.len() + STABILITY_GUARD_ENVS.len();
        }
        self.schema
            .iter()
            .filter(|s| !s.idle && !s.dualsense && Self::classify_tab(s) == tab)
            .count()
    }

    fn render_context_banners(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let locked = state.is_game_running();

        if locked {
            widgets::callout_banner(
                ui,
                BadgeTone::Crimson,
                "Graphics Studio Locked — Game Running",
                "settings.ini and root launch files are read-only while Grand Theft Auto VI is running (423 LOCKED) so launcher edits never race the in-game F10 overlay.",
                None,
            );
            ui.add_space(6.0);
        }

        if let Some(ref err) = self.load_error.clone() {
            if widgets::callout_banner(
                ui,
                BadgeTone::Crimson,
                "Could Not Load Graphics State",
                err,
                Some("Retry"),
            ) {
                self.request_reload(state, true);
            }
            ui.add_space(6.0);
        }

        if let Some(ref lost_key) = self.disk.lost_with.clone() {
            widgets::callout_banner(
                ui,
                BadgeTone::Gold,
                "Last-Run Setting Recovery Flagged (lost-with.txt)",
                &format!(
                    "Hustler recorded \"{lost_key}\" in lost-with.txt after an interrupted session and will auto-reset that key on next launch."
                ),
                None,
            );
            ui.add_space(6.0);
        }

        if state.console_tier == ConsoleTier::SeriesS
            && self.state_loaded
            && !self.disk.settings_ini_exists
        {
            if widgets::callout_banner(
                ui,
                BadgeTone::Gold,
                "Xbox Series S Profile Not Initialized Yet",
                "data-series-s\\7952987A\\settings.ini does not exist yet. Hustler auto-bootstraps it at 1920x1080 on first Series S launch — or initialize it right now to pre-configure Series S.",
                if locked {
                    None
                } else {
                    Some("Initialize Series S (1920x1080)")
                },
            ) {
                state.rpc.call(
                    "gfx:bootstrap_s",
                    "graphics:apply_changes",
                    json!({
                        "console": "s",
                        "patch": { "resolution": "1920x1080" },
                        "sync_rays_txt": true
                    }),
                );
            }
            ui.add_space(6.0);
        }
    }

    fn render_upscaling_header(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let locked = state.is_game_running();

        // 1. 5-DLL NVIDIA Hardware Telemetry Strip
        let dlls = &self.disk.dlss_dlls;
        let hw_items = [
            ("DLSS Super Res", "nvngx_dlss.dll", dlls.dlss),
            ("Ray Reconstruction", "nvngx_dlssd.dll", dlls.dlssd),
            ("Streamline / FG", "sl.interposer.dll", dlls.streamline),
            ("DLSS 5 Neural (50)", "nvngx_dlssnr.dll", dlls.dlssnr),
            ("Reflex 2 Warp (50)", "nvngx_latewarp.dll", dlls.latewarp),
        ];

        ui.columns(5, |cols| {
            for (col, (title, dll, present)) in cols.iter_mut().zip(hw_items.iter()) {
                let border = if *present {
                    BadgeTone::Mint.border()
                } else {
                    theme::BORDER_SUBTLE
                };
                Frame::new()
                    .fill(theme::BG_SURFACE_1)
                    .stroke(Stroke::new(1.0, border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(col, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(*title)
                                    .font(theme::font_semibold(11.5))
                                    .color(theme::TEXT_PRIMARY),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(*dll)
                                    .font(theme::font_mono(10.0))
                                    .color(theme::TEXT_MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    widgets::pill_badge(
                                        ui,
                                        if *present { "Ready" } else { "Absent" },
                                        if *present {
                                            BadgeTone::Mint
                                        } else {
                                            BadgeTone::Muted
                                        },
                                    );
                                },
                            );
                        });
                    });
            }
        });

        ui.add_space(8.0);

        // 2. Inline VISE Frame Gen Compatibility Banner
        if self.disk.vise_fg_conflict {
            if widgets::callout_banner(
                ui,
                BadgeTone::Gold,
                "VISE Frame Gen Conflict Detected (bin\\vise.ini)",
                "bin\\vise.ini currently sets frame_gen_compat = off, which disables NVIDIA DLSS Frame Generation. Click to set frame_gen_compat = safe.",
                if locked {
                    None
                } else {
                    Some("Fix: Set frame_gen_compat = safe")
                },
            ) {
                state
                    .rpc
                    .call("gfx:fix_vise_fg", "launch:fix_vise_fg_compat", json!({}));
            }
            ui.add_space(6.0);
        }

        // 3. Inline NGX Crash Marker Recovery Banners
        for marker in self.disk.crash_markers.clone() {
            let detail = if marker.detail.is_empty() {
                format!("Detected %TEMP%\\{} — auto-disables DLSS 5 NR / Reflex 2 Frame Warp until cleared.", marker.name)
            } else {
                format!("%TEMP%\\{} — {}", marker.name, marker.detail)
            };
            if widgets::callout_banner(
                ui,
                BadgeTone::Crimson,
                "Stale NVIDIA NGX Crash Marker",
                &detail,
                if locked {
                    None
                } else {
                    Some("Safe Clear Marker")
                },
            ) {
                state.rpc.call(
                    "gfx:clear_marker",
                    "launch:clear_crash_marker",
                    json!({ "id": marker.id, "marker": marker.name }),
                );
            }
            ui.add_space(6.0);
        }

        // 4. Synced Global Root Launch Files (dlss-preset.txt, rr-preset.txt, rays.txt)
        let eff_dlss_p = self.effective_dlss_preset();
        let eff_rr_p = self.effective_rr_preset();
        let eff_rays = self.effective_rays();
        let lock_rr = self.effective_lock_larp_rr();
        let mut jump_to_env = false;
        let mut next_dlss_preset: Option<String> = None;
        let mut next_rr_preset: Option<String> = None;

        ui.columns(3, |cols| {
            // dlss-preset.txt
            let dlss_dirty = self.draft_dlss_preset.is_some();
            widgets::accent_card(
                &mut cols[0],
                if dlss_dirty {
                    theme::ACCENT_GOLD
                } else {
                    theme::ACCENT_VIOLET
                },
                |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("DLSS SR Model Preset")
                                .font(theme::font_semibold(12.5))
                                .color(theme::TEXT_PRIMARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            widgets::pill_badge(ui, "dlss-preset.txt", BadgeTone::Violet);
                        });
                    });
                    ui.label(
                        RichText::new("Auto (\"a\") omits LARP_DLSS_PRESET -> K for DLAA-Bal, M for Perf, L for UPerf.")
                            .font(theme::font_body(11.0))
                            .color(theme::TEXT_MUTED),
                    );
                    let cur_lbl = DLSS_PRESET_LABELS
                        .iter()
                        .find(|(v, _)| v.eq_ignore_ascii_case(&eff_dlss_p))
                        .map(|(_, l)| *l)
                        .unwrap_or(&eff_dlss_p);
                    ui.add_enabled_ui(!locked, |ui| {
                        ComboBox::from_id_salt("gfx_root_dlss_preset")
                            .width(ui.available_width())
                            .selected_text(cur_lbl)
                            .show_ui(ui, |ui| {
                                for &(val, lbl) in DLSS_PRESET_LABELS {
                                    if ui
                                        .selectable_label(eff_dlss_p.eq_ignore_ascii_case(val), lbl)
                                        .clicked()
                                    {
                                        next_dlss_preset = Some(val.to_string());
                                    }
                                }
                            });
                    });
                },
            );

            // rr-preset.txt
            let rr_dirty = self.draft_rr_preset.is_some();
            widgets::accent_card(
                &mut cols[1],
                if rr_dirty {
                    theme::ACCENT_GOLD
                } else {
                    theme::ACCENT_VIOLET
                },
                |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("RR Denoiser Model Preset")
                                .font(theme::font_semibold(12.5))
                                .color(theme::TEXT_PRIMARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            widgets::pill_badge(ui, "rr-preset.txt", BadgeTone::Violet);
                        });
                    });
                    ui.label(
                        RichText::new("Auto (\"a\") omits LARP_DLSS_RR_PRESET so engine selects Preset F cleanly.")
                            .font(theme::font_body(11.0))
                            .color(theme::TEXT_MUTED),
                    );
                    let cur_lbl = RR_PRESET_LABELS
                        .iter()
                        .find(|(v, _)| v.eq_ignore_ascii_case(&eff_rr_p))
                        .map(|(_, l)| *l)
                        .unwrap_or(&eff_rr_p);
                    ui.add_enabled_ui(!locked, |ui| {
                        ComboBox::from_id_salt("gfx_root_rr_preset")
                            .width(ui.available_width())
                            .selected_text(cur_lbl)
                            .show_ui(ui, |ui| {
                                for &(val, lbl) in RR_PRESET_LABELS {
                                    if ui
                                        .selectable_label(eff_rr_p.eq_ignore_ascii_case(val), lbl)
                                        .clicked()
                                    {
                                        next_rr_preset = Some(val.to_string());
                                    }
                                }
                            });
                    });
                },
            );

            // rays.txt parity indicator
            widgets::accent_card(&mut cols[2], theme::ACCENT_PINK, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("PLAY.cmd RR Parity")
                            .font(theme::font_semibold(12.5))
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        widgets::pill_badge(
                            ui,
                            &format!("rays.txt = {eff_rays}"),
                            if eff_rays == "y" {
                                BadgeTone::Pink
                            } else {
                                BadgeTone::Neutral
                            },
                        );
                    });
                });
                ui.label(
                    RichText::new("Auto-synced with active console Ray Reconstruction. Launcher omits LARP_RR by default.")
                        .font(theme::font_body(11.0))
                        .color(theme::TEXT_MUTED),
                );
                ui.horizontal(|ui| {
                    widgets::pill_badge(
                        ui,
                        if lock_rr {
                            "LARP_RR Locked"
                        } else {
                            "F10 Unlocked"
                        },
                        if lock_rr {
                            BadgeTone::Gold
                        } else {
                            BadgeTone::Teal
                        },
                    );
                    if widgets::ghost_button(ui, "Env Option ->").clicked() {
                        jump_to_env = true;
                    }
                });
            });
        });

        if let Some(v) = next_dlss_preset {
            self.set_dlss_preset_draft(v, state);
        }
        if let Some(v) = next_rr_preset {
            self.set_rr_preset_draft(v, state);
        }
        if jump_to_env {
            self.active_tab = GraphicsSubTab::LaunchEnv;
            self.search_query.clear();
        }

        ui.add_space(8.0);
    }

    fn render_setting_row(
        &mut self,
        ui: &mut Ui,
        setting: &SchemaSetting,
        show_tab_badge: bool,
        state: &mut SharedAppState,
    ) {
        let locked = state.is_game_running();
        let eff_val = self.effective_value(&setting.key);
        let dirty = self.is_key_dirty(&setting.key);
        let modified = self.is_key_modified(&setting.key);

        // Live Dependency Evaluation
        let dlss_off = self.effective_value("upscaler").eq_ignore_ascii_case("off");
        let fg_val = self.effective_value("frame_generation");
        let fg_active = !fg_val.eq_ignore_ascii_case("off") && !fg_val.eq_ignore_ascii_case("default");
        let fw_on = self.effective_value("frame_warp").eq_ignore_ascii_case("on");
        let fw_with_fg = self.effective_env("LARP_FRAME_WARP_WITH_FG") == "1";

        let mut guard_disabled = false;
        let mut note: Option<(String, BadgeTone)> = None;
        let mut jump_to_fw_env = false;
        let mut extra_badges: Vec<(String, BadgeTone)> = Vec::new();

        match setting.key.as_str() {
            "resolution" => {
                if Self::is_ultrawide_resolution(&eff_val) {
                    extra_badges.push(("Ultrawide Auto-Patch".to_string(), BadgeTone::Violet));
                }
            }
            "ray_reconstruction" => {
                if dlss_off {
                    guard_disabled = true;
                    note = Some((
                        "Requires Upscaler = DLSS before enabling Ray Reconstruction.".to_string(),
                        BadgeTone::Gold,
                    ));
                } else if !self.disk.dlss_dlls.dlssd {
                    guard_disabled = true;
                    note = Some((
                        "bin\\dlss\\nvngx_dlssd.dll not detected — fetch NVIDIA runtimes in Setup Wizard."
                            .to_string(),
                        BadgeTone::Gold,
                    ));
                }
            }
            "frame_generation" => {
                extra_badges.push(("2x: RTX 40+ / 3x-4x: RTX 50+".to_string(), BadgeTone::Violet));
                if dlss_off {
                    guard_disabled = true;
                    note = Some((
                        "DLSS Frame Generation requires Upscaler = DLSS.".to_string(),
                        BadgeTone::Gold,
                    ));
                } else if !self.disk.dlss_dlls.streamline {
                    guard_disabled = true;
                    note = Some((
                        "bin\\streamline\\sl.interposer.dll not detected — fetch NVIDIA Streamline in Setup Wizard."
                            .to_string(),
                        BadgeTone::Gold,
                    ));
                }
            }
            "reflex" if fg_active => {
                extra_badges.push(("Forced >= On (FG Active)".to_string(), BadgeTone::Teal));
                note = Some((
                    "NVIDIA Streamline forces Reflex to at least On while Frame Generation is enabled."
                        .to_string(),
                    BadgeTone::Teal,
                ));
            }
            "frame_warp" => {
                extra_badges.push(("Reflex 2".to_string(), BadgeTone::Violet));
                if !self.disk.dlss_dlls.latewarp {
                    note = Some((
                        "Optional bin\\dlss\\nvngx_latewarp.dll not detected on disk.".to_string(),
                        BadgeTone::Muted,
                    ));
                } else if fw_on && fg_active && !fw_with_fg {
                    extra_badges.push(("BlockedByFg".to_string(), BadgeTone::Gold));
                    note = Some((
                        "Auto-paused while Frame Gen is active unless LARP_FRAME_WARP_WITH_FG = 1."
                            .to_string(),
                        BadgeTone::Gold,
                    ));
                }
            }
            "neural_rendering" => {
                extra_badges.push(("RTX 50 / DLSS 5".to_string(), BadgeTone::Violet));
                if !self.disk.dlss_dlls.dlssnr {
                    note = Some((
                        "Requires RTX 50 GPU and NVIDIA-signed bin\\dlss\\nvngx_dlssnr.dll."
                            .to_string(),
                        BadgeTone::Gold,
                    ));
                }
            }
            "shadow_soft_shadows" => {
                if let Some(raw) = self.disk.raw_values.get("shadow_soft_shadows") {
                    let norm_legacy = match raw.to_ascii_lowercase().as_str() {
                        "low" => Some("0%"),
                        "medium" => Some("35%"),
                        "high" | "ultra" => Some("100%"),
                        _ => None,
                    };
                    if let Some(pct) = norm_legacy {
                        extra_badges.push((
                            format!("Legacy \"{raw}\" -> {pct}"),
                            BadgeTone::Gold,
                        ));
                    }
                }
            }
            "bvh_quality" => {
                if eff_val.eq_ignore_ascii_case("ultra+") {
                    extra_badges.push(("1400 MiB RT Arena".to_string(), BadgeTone::Violet));
                }
            }
            "reflection_quality" => {
                extra_badges.push(("Live Change Crash Risk".to_string(), BadgeTone::Crimson));
                note = Some((
                    "Warning: changing Reflection Quality mid-game can crash — safe to change here before launch."
                        .to_string(),
                    BadgeTone::Crimson,
                ));
            }
            _ => {}
        }

        if setting.no_reader {
            extra_badges.push(("No Active Reader".to_string(), BadgeTone::Muted));
        }

        // Env-Locked detection (from process env, launcher-prefs.json, live env draft, or lock_larp_rr_env)
        let locked_by_env_var: Option<String> = self
            .disk
            .env_locked
            .get(&setting.key)
            .cloned()
            .or_else(|| {
                setting.env_var.as_deref().and_then(|ev| {
                    if !self.effective_env(ev).is_empty() {
                        Some(ev.to_string())
                    } else {
                        None
                    }
                })
            })
            .or_else(|| {
                if setting.key == "ray_reconstruction" && self.effective_lock_larp_rr() {
                    Some("LARP_RR".to_string())
                } else {
                    None
                }
            });

        // Only surface schema.warning if distinct from about text (zero duplicate notes like HDR10!)
        if note.is_none() {
            if let Some(ref w) = setting.warning {
                let about_lc = setting.about.to_ascii_lowercase();
                let w_prefix: String = w.to_ascii_lowercase().chars().take(28).collect();
                if !about_lc.contains(&w_prefix) {
                    note = Some((w.clone(), BadgeTone::Gold));
                }
            }
        }

        let ctrl_disabled = locked || guard_disabled;
        let mut next_value: Option<String> = None;

        let border_col = if setting.key == "reflection_quality" {
            BadgeTone::Crimson.border()
        } else if dirty {
            BadgeTone::Gold.border()
        } else if modified {
            BadgeTone::Teal.border()
        } else {
            theme::BORDER_SUBTLE
        };

        let left_accent = if dirty {
            Some(theme::ACCENT_GOLD)
        } else if modified {
            Some(theme::ACCENT_TEAL)
        } else if setting.key == "reflection_quality" {
            Some(theme::ACCENT_CRIMSON)
        } else {
            None
        };

        let resp = Frame::new()
            .fill(theme::BG_SURFACE_1)
            .stroke(Stroke::new(1.0, border_col))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    // Left Info Column
                    let ctrl_reserve = 320.0_f32;
                    let info_w = (ui.available_width() - ctrl_reserve).max(240.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(info_w, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(&setting.label)
                                        .font(theme::font_semibold(13.5))
                                        .color(if guard_disabled {
                                            theme::TEXT_MUTED
                                        } else {
                                            theme::TEXT_PRIMARY
                                        }),
                                );
                                ui.label(
                                    RichText::new(&setting.key)
                                        .font(theme::font_mono(11.0))
                                        .color(theme::TEXT_MUTED),
                                );
                                let (w_lbl, w_tone) = match setting.when {
                                    ApplyWhen::Now => ("Live in F10", BadgeTone::Teal),
                                    ApplyWhen::Reset => ("Reset Pipeline", BadgeTone::Violet),
                                    ApplyWhen::Start => ("Restart Required", BadgeTone::Gold),
                                    ApplyWhen::StartToEnable => ("Start-to-Enable", BadgeTone::Pink),
                                };
                                pill_badge_with_tip(
                                    ui,
                                    w_lbl,
                                    w_tone,
                                    setting.when_detail.as_deref(),
                                );
                                if let Some(ref ev) = locked_by_env_var {
                                    let tip = format!(
                                        "Locked in the in-game F10 overlay by environment variable {ev}."
                                    );
                                    pill_badge_with_tip(
                                        ui,
                                        "Env Locked",
                                        BadgeTone::Gold,
                                        Some(&tip),
                                    );
                                }
                                if show_tab_badge {
                                    widgets::pill_badge(
                                        ui,
                                        Self::classify_tab(setting).label(),
                                        BadgeTone::Neutral,
                                    );
                                }
                                for (lbl, tone) in &extra_badges {
                                    widgets::pill_badge(ui, lbl, *tone);
                                }
                                if dirty {
                                    widgets::pill_badge(ui, "Unsaved", BadgeTone::Gold);
                                }
                            });

                            if !setting.about.is_empty() {
                                ui.label(
                                    RichText::new(&setting.about)
                                        .font(theme::font_body(12.0))
                                        .color(theme::TEXT_SECONDARY),
                                );
                            }

                            if let Some((ref text, tone)) = note {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(text)
                                            .font(theme::font_body(11.5))
                                            .color(tone.accent()),
                                    );
                                    if setting.key == "frame_warp"
                                        && fw_on
                                        && fg_active
                                        && !fw_with_fg
                                        && widgets::accent_button(
                                            ui,
                                            "Configure LARP_FRAME_WARP_WITH_FG",
                                            BadgeTone::Gold,
                                        )
                                        .clicked()
                                    {
                                        jump_to_fw_env = true;
                                    }
                                });
                            }
                        },
                    );

                    // Right Control Column
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if (modified || dirty) && !locked {
                            let tip = if dirty {
                                format!("Revert to disk ({})", self.disk_value(&setting.key))
                            } else {
                                "Reset to engine default".to_string()
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Reset")
                                            .font(theme::font_body(11.0))
                                            .color(theme::TEXT_MUTED),
                                    )
                                    .fill(theme::BG_SURFACE_2)
                                    .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
                                    .corner_radius(CornerRadius::same(6)),
                                )
                                .on_hover_text(tip)
                                .clicked()
                            {
                                next_value = Some(if eff_val.eq_ignore_ascii_case("default") {
                                    self.disk_value(&setting.key).to_string()
                                } else {
                                    "default".to_string()
                                });
                            }
                        }

                        if let Some(changed_val) =
                            self.render_setting_control(ui, setting, &eff_val, ctrl_disabled)
                        {
                            next_value = Some(changed_val);
                        }
                    });
                });
            });

        if let Some(accent) = left_accent {
            let r = resp.response.rect;
            let bar = egui::Rect::from_min_max(
                egui::Pos2::new(r.left() + 1.0, r.top() + 7.0),
                egui::Pos2::new(r.left() + 4.0, r.bottom() - 7.0),
            );
            ui.painter()
                .rect_filled(bar, CornerRadius::same(2), accent);
        }

        if let Some(nv) = next_value {
            self.set_setting_draft(&setting.key, nv, state);
        }
        if jump_to_fw_env {
            self.active_tab = GraphicsSubTab::LaunchEnv;
            self.search_query = "LARP_FRAME_WARP_WITH_FG".to_string();
        }
    }

    fn render_setting_control(
        &self,
        ui: &mut Ui,
        setting: &SchemaSetting,
        eff_val: &str,
        disabled: bool,
    ) -> Option<String> {
        // Dedicated interactive sliders for first_person_fov (60..120) and gamma (0..30)
        if setting.key == "first_person_fov" || setting.key == "gamma" {
            let is_fov = setting.key == "first_person_fov";
            let (min_v, max_v, def_num) = if is_fov { (60i32, 120i32, 80i32) } else { (0, 30, 15) };
            let is_default = eff_val.eq_ignore_ascii_case("default");
            let mut num = if is_default {
                def_num
            } else {
                eff_val.parse::<i32>().unwrap_or(def_num).clamp(min_v, max_v)
            };
            let mut result: Option<String> = None;

            ui.horizontal(|ui| {
                ui.spacing_mut().slider_width = 115.0;
                if !is_default {
                    let slider_resp = ui.add_enabled(
                        !disabled,
                        egui::Slider::new(&mut num, min_v..=max_v).show_value(false),
                    );
                    if slider_resp.changed() {
                        result = Some(num.to_string());
                    }
                    let readout = if is_fov {
                        format!("{num} deg")
                    } else {
                        format!("{num} ({:.2})", (num as f32) * 0.0533 + 1.6)
                    };
                    ui.label(
                        RichText::new(readout)
                            .font(theme::font_mono(11.5))
                            .color(theme::TEXT_PRIMARY),
                    );
                }
                let mode_lbl = if is_default {
                    format!("Default ({})", setting.default_display)
                } else {
                    "Custom".to_string()
                };
                if ui
                    .add_enabled(
                        !disabled,
                        egui::Button::new(
                            RichText::new(mode_lbl)
                                .font(theme::font_semibold(11.5))
                                .color(if is_default {
                                    theme::TEXT_SECONDARY
                                } else {
                                    theme::ACCENT_TEAL
                                }),
                        )
                        .fill(if is_default {
                            theme::BG_SURFACE_2
                        } else {
                            BadgeTone::Teal.fill()
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if is_default {
                                theme::BORDER_STRONG
                            } else {
                                BadgeTone::Teal.border()
                            },
                        ))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    result = Some(if is_default {
                        def_num.to_string()
                    } else {
                        "default".to_string()
                    });
                }
            });
            return result;
        }

        // Compact 3-state segmented control for off/on switches
        if setting.choices.len() == 2
            && setting.choices[0] == "off"
            && setting.choices[1] == "on"
        {
            let mut idx: usize = if eff_val.eq_ignore_ascii_case("off") {
                1
            } else if eff_val.eq_ignore_ascii_case("on") {
                2
            } else {
                0
            };
            let def_lbl = if !setting.default_display.is_empty()
                && setting.default_display != "default"
                && setting.default_display != "engine"
            {
                format!("Def ({})", setting.default_display)
            } else {
                "Default".to_string()
            };
            if widgets::segmented_control(
                ui,
                &mut idx,
                &[(0, def_lbl.as_str()), (1, "Off"), (2, "On")],
                !disabled,
            ) {
                return Some(match idx {
                    1 => "off".to_string(),
                    2 => "on".to_string(),
                    _ => "default".to_string(),
                });
            }
            return None;
        }

        // Compact segmented control for short 3-4 item sets (e.g. reflex, frame_generation, taa, quality)
        if setting.choices.len() <= 4
            && setting.key != "resolution"
            && setting.choices.iter().all(|c| c.len() <= 7)
        {
            let mut idx: usize = setting
                .choices
                .iter()
                .position(|c| c.eq_ignore_ascii_case(eff_val))
                .map(|i| i + 1)
                .unwrap_or(0);
            let mut opts: Vec<(usize, &str)> = Vec::with_capacity(setting.choices.len() + 1);
            opts.push((0, "Def"));
            for (i, c) in setting.choices.iter().enumerate() {
                opts.push((i + 1, c.as_str()));
            }
            if widgets::segmented_control(ui, &mut idx, &opts, !disabled) {
                return Some(if idx == 0 {
                    "default".to_string()
                } else {
                    setting.choices[idx - 1].clone()
                });
            }
            return None;
        }

        // Dropdown ComboBox for longer lists (resolution, frame_rate, HDR nits, soft shadows, etc.)
        let def_hint = if !setting.default_display.is_empty() && setting.default_display != "default" {
            format!("Default ({})", setting.default_display)
        } else {
            "Default".to_string()
        };
        let selected_text = if eff_val.eq_ignore_ascii_case("default") {
            def_hint.clone()
        } else if setting.key == "resolution" && Self::is_ultrawide_resolution(eff_val) {
            format!("{eff_val} (Ultrawide)")
        } else {
            eff_val.to_string()
        };

        let mut picked: Option<String> = None;
        ui.add_enabled_ui(!disabled, |ui| {
            ComboBox::from_id_salt(("gfx_ctrl", &setting.key))
                .width(195.0)
                .selected_text(selected_text)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(eff_val.eq_ignore_ascii_case("default"), &def_hint)
                        .clicked()
                    {
                        picked = Some("default".to_string());
                    }
                    for choice in &setting.choices {
                        let lbl = if setting.key == "resolution"
                            && Self::is_ultrawide_resolution(choice)
                        {
                            format!("{choice} (Ultrawide)")
                        } else {
                            choice.clone()
                        };
                        if ui
                            .selectable_label(eff_val.eq_ignore_ascii_case(choice), lbl)
                            .clicked()
                        {
                            picked = Some(choice.clone());
                        }
                    }
                });
        });
        picked
    }

    fn render_engine_quality_tab(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        widgets::callout_banner(
            ui,
            BadgeTone::Pink,
            "80 Engine Quality & Ray-Tracing Settings ([untested])",
            "Overrides Xbox Series X/S engine defaults. Reflection Quality is flagged Restart Required due to reported live-change crashes in F10.",
            None,
        );
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::ghost_button(ui, "Collapse All").clicked() {
                    self.open_accordions.clear();
                }
                if widgets::ghost_button(ui, "Expand All").clicked() {
                    for &a in EngineAccordion::ALL {
                        self.open_accordions.insert(a);
                    }
                }
            });
        });

        let engine_settings: Vec<SchemaSetting> = self
            .schema
            .iter()
            .filter(|s| !s.idle && !s.dualsense && Self::classify_tab(s) == GraphicsSubTab::Engine)
            .cloned()
            .collect();

        for &acc in EngineAccordion::ALL {
            let group_all: Vec<&SchemaSetting> = engine_settings
                .iter()
                .filter(|s| Self::classify_engine_accordion(s) == acc)
                .collect();
            let filtered: Vec<SchemaSetting> = group_all
                .iter()
                .filter(|s| self.matches_setting_filter(s))
                .map(|s| (*s).clone())
                .collect();

            if self.modified_only && filtered.is_empty() {
                continue;
            }

            let custom_count = group_all
                .iter()
                .filter(|s| self.is_key_modified(&s.key))
                .count();
            let dirty_count = group_all
                .iter()
                .filter(|s| self.is_key_dirty(&s.key))
                .count();
            let is_open = self.open_accordions.contains(&acc) || self.modified_only;

            widgets::surface_card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let arrow = if is_open { "v" } else { ">" };
                let header_clicked = ui
                    .horizontal(|ui| {
                        let btn = egui::Button::new(
                            RichText::new(format!("{arrow}  {}", acc.title()))
                                .font(theme::font_display(14.5))
                                .color(theme::TEXT_PRIMARY),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE);
                        let resp = ui.add(btn);
                        ui.label(
                            RichText::new(acc.subtitle())
                                .font(theme::font_body(11.5))
                                .color(theme::TEXT_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            widgets::pill_badge(
                                ui,
                                &format!("{} keys", filtered.len()),
                                BadgeTone::Neutral,
                            );
                            if custom_count > 0 {
                                widgets::pill_badge(
                                    ui,
                                    &format!("{custom_count} custom"),
                                    BadgeTone::Teal,
                                );
                            }
                            if dirty_count > 0 {
                                widgets::pill_badge(
                                    ui,
                                    &format!("{dirty_count} unsaved"),
                                    BadgeTone::Gold,
                                );
                            }
                        });
                        resp.clicked()
                    })
                    .inner;

                if header_clicked {
                    if self.open_accordions.contains(&acc) {
                        self.open_accordions.remove(&acc);
                    } else {
                        self.open_accordions.insert(acc);
                    }
                }

                if is_open {
                    ui.add_space(6.0);
                    if acc == EngineAccordion::LodMatrix {
                        self.render_lod_matrix(ui, &filtered, state);
                    } else {
                        for s in &filtered {
                            self.render_setting_row(ui, s, false, state);
                            ui.add_space(5.0);
                        }
                    }
                }
            });
            ui.add_space(6.0);
        }
    }

    fn render_lod_matrix(
        &mut self,
        ui: &mut Ui,
        items: &[SchemaSetting],
        state: &mut SharedAppState,
    ) {
        let locked = state.is_game_running();
        let mut pending_change: Option<(String, String)> = None;

        for chunk in items.chunks(2) {
            ui.columns(2, |cols| {
                for (col, s) in cols.iter_mut().zip(chunk.iter()) {
                    let eff = self.effective_value(&s.key);
                    let dirty = self.is_key_dirty(&s.key);
                    let modified = self.is_key_modified(&s.key);
                    let border = if dirty {
                        BadgeTone::Gold.border()
                    } else if modified {
                        BadgeTone::Teal.border()
                    } else {
                        theme::BORDER_SUBTLE
                    };
                    Frame::new()
                        .fill(theme::BG_INPUT)
                        .stroke(Stroke::new(1.0, border))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(10, 7))
                        .show(col, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    ui.label(
                                        RichText::new(&s.label)
                                            .font(theme::font_semibold(12.0))
                                            .color(theme::TEXT_PRIMARY),
                                    )
                                    .on_hover_text(&s.about);
                                    ui.label(
                                        RichText::new(&s.key)
                                            .font(theme::font_mono(10.0))
                                            .color(theme::TEXT_MUTED),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if (modified || dirty)
                                            && !locked
                                            && widgets::ghost_button(ui, "Def").clicked()
                                        {
                                            pending_change =
                                                Some((s.key.clone(), "default".to_string()));
                                        }
                                        let sel_txt = if eff.eq_ignore_ascii_case("default") {
                                            "Default".to_string()
                                        } else {
                                            format!("{eff}x")
                                        };
                                        ui.add_enabled_ui(!locked, |ui| {
                                            ComboBox::from_id_salt(("gfx_lod", &s.key))
                                                .width(102.0)
                                                .selected_text(sel_txt)
                                                .show_ui(ui, |ui| {
                                                    if ui
                                                        .selectable_label(
                                                            eff.eq_ignore_ascii_case("default"),
                                                            "Default",
                                                        )
                                                        .clicked()
                                                    {
                                                        pending_change = Some((
                                                            s.key.clone(),
                                                            "default".to_string(),
                                                        ));
                                                    }
                                                    for c in &s.choices {
                                                        if ui
                                                            .selectable_label(
                                                                eff.eq_ignore_ascii_case(c),
                                                                format!("{c}x"),
                                                            )
                                                            .clicked()
                                                        {
                                                            pending_change =
                                                                Some((s.key.clone(), c.clone()));
                                                        }
                                                    }
                                                });
                                        });
                                    },
                                );
                            });
                        });
                }
            });
            ui.add_space(5.0);
        }

        if let Some((k, v)) = pending_change {
            self.set_setting_draft(&k, v, state);
        }
    }

    fn render_launch_env_tab(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let locked = state.is_game_running();

        widgets::callout_banner(
            ui,
            BadgeTone::Teal,
            "Direct-Launch Environment Overrides (.launcher/launcher-prefs.json)",
            "Applied AFTER the PLAY.cmd baseline when launching directly via Hustler parity. All overrides take effect on next launch and never leak to external non-Hustler runners.",
            None,
        );
        ui.add_space(8.0);

        // Special card: lock_larp_rr_env toggle
        let mut lock_rr = self.effective_lock_larp_rr();
        let lock_dirty = self.draft_lock_larp_rr.is_some();
        widgets::accent_card(
            ui,
            if lock_dirty {
                theme::ACCENT_GOLD
            } else if lock_rr {
                theme::ACCENT_TEAL
            } else {
                theme::BORDER_STRONG
            },
            |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new("Force-Lock Ray Reconstruction via LARP_RR Env")
                                    .font(theme::font_semibold(13.5))
                                    .color(theme::TEXT_PRIMARY),
                            );
                            ui.label(
                                RichText::new("lock_larp_rr_env")
                                    .font(theme::font_mono(11.0))
                                    .color(theme::TEXT_MUTED),
                            );
                            widgets::pill_badge(ui, "Next Launch", BadgeTone::Gold);
                            if lock_dirty {
                                widgets::pill_badge(ui, "Unsaved", BadgeTone::Gold);
                            }
                        });
                        ui.label(
                            RichText::new("Default OFF: launcher omits LARP_RR so settings.ini arms RR at boot while staying toggleable OFF live in F10. Enable only to force strict PLAY.cmd env locking.")
                                .font(theme::font_body(12.0))
                                .color(theme::TEXT_SECONDARY),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::toggle_switch(ui, &mut lock_rr, !locked).changed() {
                            self.set_lock_larp_rr_draft(lock_rr, state);
                        }
                        ui.label(
                            RichText::new(if lock_rr {
                                "Pass LARP_RR"
                            } else {
                                "Omit LARP_RR"
                            })
                            .font(theme::font_body(12.0))
                            .color(theme::TEXT_SECONDARY),
                        );
                    });
                });
            },
        );

        ui.add_space(8.0);

        // Group advanced_env items by their group label in deterministic order
        let mut group_order: Vec<String> = Vec::new();
        for item in &self.advanced_env {
            if !group_order.contains(&item.group) {
                group_order.push(item.group.clone());
            }
        }

        let mut env_change: Option<(String, String)> = None;

        for grp in group_order {
            let items: Vec<SchemaEnvVar> = self
                .advanced_env
                .iter()
                .filter(|it| {
                    it.group == grp && self.matches_env_filter(&it.var, &it.label, &it.about)
                })
                .cloned()
                .collect();
            if items.is_empty() {
                continue;
            }
            widgets::surface_card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(&grp)
                            .font(theme::font_display(14.5))
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        widgets::pill_badge(
                            ui,
                            &format!("{} vars", items.len()),
                            BadgeTone::Neutral,
                        );
                    });
                });
                ui.add_space(6.0);
                for chunk in items.chunks(2) {
                    ui.columns(2, |cols| {
                        for (col, it) in cols.iter_mut().zip(chunk.iter()) {
                            if let Some(ch) = self.render_env_card(
                                col,
                                &it.var,
                                &it.label,
                                &it.about,
                                &it.baseline,
                                &it.choices,
                                locked,
                            ) {
                                env_change = Some((it.var.clone(), ch));
                            }
                        }
                    });
                    ui.add_space(6.0);
                }
            });
            ui.add_space(8.0);
        }

        // Stability Guards section
        let guards: Vec<(&str, &str, &str, &str)> = STABILITY_GUARD_ENVS
            .iter()
            .copied()
            .filter(|(var, lbl, about, _)| self.matches_env_filter(var, lbl, about))
            .collect();
        if !guards.is_empty() {
            let guard_choices = vec!["".to_string(), "1".to_string(), "0".to_string()];
            widgets::surface_card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Engine Stability Guards")
                            .font(theme::font_display(14.5))
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        widgets::pill_badge(
                            ui,
                            &format!("{} vars", guards.len()),
                            BadgeTone::Neutral,
                        );
                    });
                });
                ui.add_space(6.0);
                for chunk in guards.chunks(2) {
                    ui.columns(2, |cols| {
                        for (col, &(var, lbl, about, base)) in cols.iter_mut().zip(chunk.iter()) {
                            if let Some(ch) = self.render_env_card(
                                col,
                                var,
                                lbl,
                                about,
                                base,
                                &guard_choices,
                                locked,
                            ) {
                                env_change = Some((var.to_string(), ch));
                            }
                        }
                    });
                    ui.add_space(6.0);
                }
            });
        }

        if let Some((var, val)) = env_change {
            self.set_env_draft(&var, val, state);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_env_card(
        &self,
        ui: &mut Ui,
        var: &str,
        label: &str,
        about: &str,
        baseline: &str,
        choices: &[String],
        locked: bool,
    ) -> Option<String> {
        let eff = self.effective_env(var);
        let dirty = self.draft_env_overrides.contains_key(var);
        let overridden = !eff.is_empty();
        let border = if dirty {
            BadgeTone::Gold.border()
        } else if overridden {
            BadgeTone::Teal.border()
        } else {
            theme::BORDER_SUBTLE
        };

        let mut changed: Option<String> = None;
        Frame::new()
            .fill(theme::BG_INPUT)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(var)
                            .font(theme::font_mono(11.5))
                            .color(theme::ACCENT_TEAL),
                    );
                    widgets::pill_badge(ui, &format!("Baseline: {baseline}"), BadgeTone::Neutral);
                    if dirty {
                        widgets::pill_badge(ui, "Unsaved", BadgeTone::Gold);
                    } else if overridden {
                        widgets::pill_badge(ui, "Override", BadgeTone::Teal);
                    }
                });
                ui.label(
                    RichText::new(label)
                        .font(theme::font_semibold(12.5))
                        .color(theme::TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new(about)
                        .font(theme::font_body(11.5))
                        .color(theme::TEXT_SECONDARY),
                );
                ui.horizontal(|ui| {
                    let sel_lbl = if eff.is_empty() {
                        format!("Use Baseline ({baseline})")
                    } else {
                        eff.clone()
                    };
                    ui.add_enabled_ui(!locked, |ui| {
                        ComboBox::from_id_salt(("gfx_env", var))
                            .width(180.0)
                            .selected_text(sel_lbl)
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(
                                        eff.is_empty(),
                                        format!("Use Baseline ({baseline})"),
                                    )
                                    .clicked()
                                {
                                    changed = Some(String::new());
                                }
                                for c in choices {
                                    if c.is_empty() {
                                        continue;
                                    }
                                    if ui.selectable_label(eff == *c, c).clicked() {
                                        changed = Some(c.clone());
                                    }
                                }
                            });
                    });
                    if overridden && !locked && widgets::ghost_button(ui, "Clear").clicked() {
                        changed = Some(String::new());
                    }
                });
            });
        changed
    }

    fn render_footer_crosslink(&self, ui: &mut Ui, state: &mut SharedAppState) {
        ui.add_space(10.0);
        if widgets::callout_banner(
            ui,
            BadgeTone::Neutral,
            "DualSense & Hidden Idle Keys Notice",
            "4 DualSense keys stored in settings.ini (ds_speed_limiter, ds_haptics_gain, ds_speaker, ds_police_radio) are managed in Controls Lab. 3 idle no-op keys (frame_generator, scaling_mode, sync_interval) are intentionally hidden and preserved untouched on disk.",
            Some("Open DualSense in Controls Lab"),
        ) {
            state.navigate_to_subtab(Route::Controls, "dualsense");
        }
    }

    fn render_modals(&mut self, ctx: &egui::Context, state: &mut SharedAppState) {
        // Save Preset Modal
        if self.save_preset_modal_open {
            let mut open = true;
            egui::Window::new("Save Graphics Preset Snapshot")
                .id(egui::Id::unique("gfx_save_preset_modal"))
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(Vec2::new(430.0, 175.0))
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    ui.label(
                        RichText::new(format!(
                            "Captures current {} settings.ini + rays/DLSS/RR presets into .launcher/launcher-prefs.json.",
                            state.console_tier.display_name()
                        ))
                        .font(theme::font_body(12.0))
                        .color(theme::TEXT_SECONDARY),
                    );
                    if !self.dirty_summary_lines().is_empty() {
                        widgets::callout_banner(
                            ui,
                            BadgeTone::Gold,
                            "Unsaved Edits Pending",
                            "Save pending changes first if you want them included in this snapshot.",
                            None,
                        );
                    }
                    ui.add(
                        TextEdit::singleline(&mut self.save_preset_name)
                            .hint_text("e.g. Series X 4K Quality, Max Path Tracing...")
                            .desired_width(ui.available_width()),
                    );
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let valid = !self.save_preset_name.trim().is_empty();
                            if widgets::gradient_cta_button(
                                ui,
                                "Save Snapshot",
                                None,
                                Vec2::new(135.0, 32.0),
                                valid,
                            )
                            .clicked()
                            {
                                let name = self.save_preset_name.trim().to_string();
                                state.rpc.call(
                                    "gfx:save_preset",
                                    "graphics:save_preset",
                                    json!({
                                        "name": name,
                                        "console": state.console_tier.as_str(),
                                        "include_root_presets": true
                                    }),
                                );
                                self.save_preset_modal_open = false;
                            }
                            if widgets::ghost_button(ui, "Cancel").clicked() {
                                self.save_preset_modal_open = false;
                            }
                        });
                    });
                });
            if !open {
                self.save_preset_modal_open = false;
            }
        }

        // Confirm Modal (Reset Defaults / Apply Preset / Delete Preset)
        if let Some(action) = self.confirm_action {
            let (title, body, confirm_lbl, tone) = match action {
                PendingConfirm::ResetDefaults => (
                    format!("Reset {} Graphics to Defaults", state.console_tier.display_name()),
                    format!(
                        "Reset all 126 graphics keys in {} back to engine defaults? An automatic backup is created first. DualSense keys and unknown/idle keys are preserved.",
                        self.disk.settings_ini_path
                    ),
                    "Reset to Defaults",
                    BadgeTone::Crimson,
                ),
                PendingConfirm::ApplyPreset => {
                    let pname = self
                        .presets
                        .iter()
                        .find(|p| p.id == self.selected_preset_id)
                        .map(|p| p.name.as_str())
                        .unwrap_or(&self.selected_preset_id);
                    (
                        "Apply Graphics Preset".to_string(),
                        format!(
                            "Apply snapshot \"{pname}\" to {}? Your current settings.ini is backed up automatically.",
                            state.console_tier.display_name()
                        ),
                        "Apply Preset",
                        BadgeTone::Teal,
                    )
                }
                PendingConfirm::DeletePreset => {
                    let pname = self
                        .presets
                        .iter()
                        .find(|p| p.id == self.selected_preset_id)
                        .map(|p| p.name.as_str())
                        .unwrap_or(&self.selected_preset_id);
                    (
                        "Delete Saved Preset".to_string(),
                        format!(
                            "Delete saved snapshot \"{pname}\"? This does not alter your active settings.ini."
                        ),
                        "Delete",
                        BadgeTone::Crimson,
                    )
                }
            };

            let mut open = true;
            egui::Window::new(title)
                .id(egui::Id::unique("gfx_confirm_modal"))
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(Vec2::new(440.0, 150.0))
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 12.0;
                    ui.label(
                        RichText::new(body)
                            .font(theme::font_body(12.5))
                            .color(theme::TEXT_SECONDARY),
                    );
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::accent_button(ui, confirm_lbl, tone).clicked() {
                                match action {
                                    PendingConfirm::ResetDefaults => {
                                        self.discard_draft(state);
                                        state.rpc.call(
                                            "gfx:reset_defaults",
                                            "graphics:reset_defaults",
                                            json!({
                                                "console": state.console_tier.as_str(),
                                                "include_dualsense": false
                                            }),
                                        );
                                    }
                                    PendingConfirm::ApplyPreset => {
                                        let pid = self.selected_preset_id.clone();
                                        self.discard_draft(state);
                                        state.rpc.call(
                                            "gfx:apply_preset",
                                            "graphics:apply_preset",
                                            json!({
                                                "console": state.console_tier.as_str(),
                                                "preset_id": pid
                                            }),
                                        );
                                    }
                                    PendingConfirm::DeletePreset => {
                                        let pid = self.selected_preset_id.clone();
                                        state.rpc.call(
                                            "gfx:delete_preset",
                                            "graphics:delete_preset",
                                            json!({ "preset_id": pid }),
                                        );
                                    }
                                }
                                self.confirm_action = None;
                            }
                            if widgets::ghost_button(ui, "Cancel").clicked() {
                                self.confirm_action = None;
                            }
                        });
                    });
                });
            if !open {
                self.confirm_action = None;
            }
        }
    }
}

fn pill_badge_with_tip(ui: &mut Ui, text: &str, tone: BadgeTone, tip: Option<&str>) {
    let resp = Frame::new()
        .fill(tone.fill())
        .stroke(Stroke::new(1.0, tone.border()))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .font(theme::font_semibold(11.0))
                    .color(tone.accent()),
            );
        })
        .response;
    if let Some(t) = tip {
        if !t.trim().is_empty() {
            resp.on_hover_text(t);
        }
    }
}

impl LauncherView for GraphicsView {
    fn on_enter(&mut self, state: &mut SharedAppState) {
        if let Some(sub) = state.take_requested_subtab(Route::Graphics) {
            if let Some(tab) = GraphicsSubTab::from_str_opt(&sub) {
                self.active_tab = tab;
            }
        }
        if let Some(ref ss) = state.screenshot_state {
            if let Some(tab) = GraphicsSubTab::from_str_opt(ss) {
                self.active_tab = tab;
            }
        }
        self.request_reload(state, !self.schema_loaded);
    }

    fn on_rpc_response(&mut self, msg: &RpcResponseMsg, state: &mut SharedAppState) -> bool {
        if !msg.tag.starts_with("gfx:") {
            return false;
        }
        match msg.tag.as_str() {
            "gfx:schema" => {
                match &msg.result {
                    Ok(val) => {
                        if let Some(arr) = val.get("settings") {
                            if let Ok(list) = serde_json::from_value::<Vec<SchemaSetting>>(arr.clone())
                            {
                                self.schema = list;
                            }
                        }
                        if let Some(env_arr) = val.get("advanced_env") {
                            if let Ok(list) =
                                serde_json::from_value::<Vec<SchemaEnvVar>>(env_arr.clone())
                            {
                                self.advanced_env = list;
                            }
                        }
                        self.schema_loaded = true;
                    }
                    Err(e) => {
                        self.load_error = Some(e.message.clone());
                        self.schema_loaded = true;
                    }
                }
                if self.schema_loaded && self.state_loaded {
                    self.loading = false;
                    state.view_ready_for_screenshot = true;
                }
                true
            }
            "gfx:state" => {
                match &msg.result {
                    Ok(val) => {
                        self.disk = Self::parse_disk_state(val, state.console_tier);
                        state.nav_badges.graphics_modified = self.disk.modified_count;
                        self.load_error = None;
                    }
                    Err(e) => {
                        self.load_error = Some(e.message.clone());
                    }
                }
                self.state_loaded = true;
                if self.schema_loaded && self.state_loaded {
                    self.loading = false;
                    state.view_ready_for_screenshot = true;
                }
                true
            }
            "gfx:presets" => {
                if let Ok(val) = &msg.result {
                    if let Ok(list) = serde_json::from_value::<Vec<SavedGraphicsPreset>>(val.clone())
                    {
                        self.presets = list;
                        if !self.selected_preset_id.is_empty()
                            && !self.presets.iter().any(|p| p.id == self.selected_preset_id)
                        {
                            self.selected_preset_id.clear();
                        }
                    }
                }
                true
            }
            "gfx:prefs" => {
                if let Ok(val) = &msg.result {
                    if let Ok(p) = serde_json::from_value::<LauncherPrefs>(val.clone()) {
                        self.disk.env_overrides = p.env_overrides.clone();
                        self.disk.lock_larp_rr_env = p.lock_larp_rr_env;
                        state.prefs = p;
                    }
                }
                true
            }
            "gfx:apply" => {
                match &msg.result {
                    Ok(_) => {
                        self.draft_settings.clear();
                        self.draft_dlss_preset = None;
                        self.draft_rr_preset = None;
                        self.sync_dirty(state);
                        state.push_toast(
                            BadgeTone::Mint,
                            "Graphics Saved",
                            format!(
                                "Updated {} with automatic backup.",
                                self.disk.settings_ini_path
                            ),
                        );
                        self.request_reload(state, false);
                        state.refresh_global_state();
                    }
                    Err(e) => {
                        self.sync_dirty(state);
                        state.push_toast(BadgeTone::Crimson, "Save Failed", &e.message);
                    }
                }
                true
            }
            "gfx:save_prefs" => {
                match &msg.result {
                    Ok(_) => {
                        self.draft_env_overrides.clear();
                        self.draft_lock_larp_rr = None;
                        self.sync_dirty(state);
                        state.push_toast(
                            BadgeTone::Mint,
                            "Launch Env Saved",
                            "Updated LARP_* overrides in .launcher/launcher-prefs.json.",
                        );
                        self.request_reload(state, false);
                        state.refresh_global_state();
                    }
                    Err(e) => {
                        self.sync_dirty(state);
                        state.push_toast(BadgeTone::Crimson, "Save Launch Env Failed", &e.message);
                    }
                }
                true
            }
            "gfx:bootstrap_s" => {
                match &msg.result {
                    Ok(_) => {
                        state.push_toast(
                            BadgeTone::Mint,
                            "Series S Initialized",
                            "Created data-series-s\\7952987A\\settings.ini at 1920x1080.",
                        );
                        self.request_reload(state, false);
                        state.refresh_global_state();
                    }
                    Err(e) => {
                        state.push_toast(BadgeTone::Crimson, "Bootstrap Failed", &e.message);
                    }
                }
                true
            }
            "gfx:set_console" => {
                match &msg.result {
                    Ok(val) => {
                        if let Some(t) = val
                            .get("console")
                            .and_then(|v| v.as_str())
                            .and_then(ConsoleTier::from_str_opt)
                        {
                            state.console_tier = t;
                        }
                        self.request_reload(state, false);
                        state.refresh_global_state();
                    }
                    Err(e) => {
                        state.push_toast(BadgeTone::Crimson, "Console Switch Blocked", &e.message);
                    }
                }
                true
            }
            "gfx:save_preset" => {
                match &msg.result {
                    Ok(val) => {
                        let name = val
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Snapshot");
                        if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                            self.selected_preset_id = id.to_string();
                        }
                        state.push_toast(
                            BadgeTone::Mint,
                            "Snapshot Saved",
                            format!("Saved graphics preset \"{name}\"."),
                        );
                        self.request_reload(state, false);
                    }
                    Err(e) => {
                        state.push_toast(BadgeTone::Crimson, "Save Preset Failed", &e.message);
                    }
                }
                true
            }
            "gfx:apply_preset" => {
                match &msg.result {
                    Ok(val) => {
                        let name = val
                            .get("applied_preset_name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Preset");
                        state.push_toast(
                            BadgeTone::Mint,
                            "Preset Applied",
                            format!(
                                "Applied \"{name}\" to {}.",
                                state.console_tier.display_name()
                            ),
                        );
                        self.request_reload(state, false);
                        state.refresh_global_state();
                    }
                    Err(e) => {
                        state.push_toast(BadgeTone::Crimson, "Apply Preset Failed", &e.message);
                    }
                }
                true
            }
            "gfx:delete_preset" => {
                match &msg.result {
                    Ok(_) => {
                        self.selected_preset_id.clear();
                        state.push_toast(BadgeTone::Teal, "Preset Deleted", "Removed saved preset.");
                        self.request_reload(state, false);
                    }
                    Err(e) => {
                        state.push_toast(BadgeTone::Crimson, "Delete Preset Failed", &e.message);
                    }
                }
                true
            }
            "gfx:reset_defaults" => {
                match &msg.result {
                    Ok(_) => {
                        state.push_toast(
                            BadgeTone::Mint,
                            "Defaults Restored",
                            format!(
                                "Reset {} graphics to engine defaults.",
                                state.console_tier.display_name()
                            ),
                        );
                        self.request_reload(state, false);
                        state.refresh_global_state();
                    }
                    Err(e) => {
                        state.push_toast(BadgeTone::Crimson, "Reset Failed", &e.message);
                    }
                }
                true
            }
            "gfx:clear_marker" => {
                match &msg.result {
                    Ok(_) => {
                        state.push_toast(
                            BadgeTone::Mint,
                            "Crash Marker Cleared",
                            "Removed stale NGX crash marker from %TEMP%.",
                        );
                        self.request_reload(state, false);
                        state.refresh_global_state();
                    }
                    Err(e) => {
                        state.push_toast(BadgeTone::Crimson, "Clear Failed", &e.message);
                    }
                }
                true
            }
            "gfx:fix_vise_fg" => {
                match &msg.result {
                    Ok(_) => {
                        state.push_toast(
                            BadgeTone::Mint,
                            "VISE Updated",
                            "Set frame_gen_compat = safe in bin\\vise.ini.",
                        );
                        self.request_reload(state, false);
                        state.refresh_global_state();
                    }
                    Err(e) => {
                        state.push_toast(BadgeTone::Crimson, "VISE Fix Failed", &e.message);
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn save_draft(&mut self, state: &mut SharedAppState) {
        if state.is_game_running() {
            state.push_toast(
                BadgeTone::Crimson,
                "Save Blocked",
                "Cannot modify graphics settings while Grand Theft Auto VI is running.",
            );
            return;
        }

        let has_ini = !self.draft_settings.is_empty()
            || self.draft_dlss_preset.is_some()
            || self.draft_rr_preset.is_some();

        if has_ini {
            let mut payload = json!({
                "console": self.draft_tier.as_str(),
                "patch": self.draft_settings,
                "sync_rays_txt": true
            });
            if let Some(ref dp) = self.draft_dlss_preset {
                payload["dlss_preset"] = json!(dp);
            }
            if let Some(ref rp) = self.draft_rr_preset {
                payload["rr_preset"] = json!(rp);
            }
            state
                .rpc
                .call("gfx:apply", "graphics:apply_changes", payload);
        }

        let has_env = !self.draft_env_overrides.is_empty() || self.draft_lock_larp_rr.is_some();
        if has_env {
            let mut merged_prefs = state.prefs.clone();
            for (k, v) in &self.draft_env_overrides {
                if v.trim().is_empty() {
                    merged_prefs.env_overrides.remove(k);
                } else {
                    merged_prefs.env_overrides.insert(k.clone(), v.trim().to_string());
                }
            }
            if let Some(lock) = self.draft_lock_larp_rr {
                merged_prefs.lock_larp_rr_env = lock;
            }
            if let Ok(val) = serde_json::to_value(&merged_prefs) {
                state.prefs = merged_prefs;
                state.rpc.call("gfx:save_prefs", "app:save_prefs", val);
            }
        }
    }

    fn discard_draft(&mut self, state: &mut SharedAppState) {
        self.draft_settings.clear();
        self.draft_dlss_preset = None;
        self.draft_rr_preset = None;
        self.draft_env_overrides.clear();
        self.draft_lock_larp_rr = None;
        state.set_dirty(Route::Graphics, None);
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        // React cleanly if console tier was changed from Launch Hub / Rail
        if self.last_loaded_tier != Some(state.console_tier) {
            self.request_reload(state, false);
        }
        if let Some(sub) = state.take_requested_subtab(Route::Graphics) {
            if let Some(tab) = GraphicsSubTab::from_str_opt(&sub) {
                self.active_tab = tab;
            }
        }

        // Fixed top header, toolbar & 6 wrapping tabs
        self.render_header_and_toolbar(ui, state);
        ui.add_space(8.0);

        // Scrollable Settings Body
        ScrollArea::vertical()
            .id_salt("gfx_main_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.render_context_banners(ui, state);

                if self.loading && !self.schema_loaded {
                    widgets::loading_spinner_row(ui, "Loading 133 graphics schema entries...");
                    return;
                }

                let searching = !self.search_query.trim().is_empty();
                if searching {
                    let matched_settings: Vec<SchemaSetting> = self
                        .schema
                        .iter()
                        .filter(|s| !s.idle && !s.dualsense && self.matches_setting_filter(s))
                        .cloned()
                        .collect();
                    let matched_envs: Vec<SchemaEnvVar> = self
                        .advanced_env
                        .iter()
                        .filter(|e| self.matches_env_filter(&e.var, &e.label, &e.about))
                        .cloned()
                        .collect();
                    let matched_guards: Vec<(&str, &str, &str, &str)> = STABILITY_GUARD_ENVS
                        .iter()
                        .copied()
                        .filter(|(v, l, a, _)| self.matches_env_filter(v, l, a))
                        .collect();

                    let total = matched_settings.len() + matched_envs.len() + matched_guards.len();
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "Showing {total} match{} for \"{}\" across all categories.",
                                if total == 1 { "" } else { "es" },
                                self.search_query.trim()
                            ))
                            .font(theme::font_body(12.5))
                            .color(theme::TEXT_SECONDARY),
                        );
                        if widgets::ghost_button(ui, "Clear Search").clicked() {
                            self.search_query.clear();
                        }
                    });
                    ui.add_space(6.0);

                    if total == 0 {
                        if widgets::empty_state(
                            ui,
                            "No Matching Graphics Settings",
                            "No labels, INI keys, descriptions, or LARP_* vars matched your filter.",
                            Some("Clear Filters"),
                        ) {
                            self.search_query.clear();
                            self.modified_only = false;
                        }
                    } else {
                        for s in &matched_settings {
                            self.render_setting_row(ui, s, true, state);
                            ui.add_space(5.0);
                        }
                        if !matched_envs.is_empty() || !matched_guards.is_empty() {
                            ui.add_space(6.0);
                            let locked = state.is_game_running();
                            let mut env_ch: Option<(String, String)> = None;
                            widgets::surface_card(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(
                                    RichText::new("Matching Launch Env Overrides (LARP_*)")
                                        .font(theme::font_display(14.5))
                                        .color(theme::TEXT_PRIMARY),
                                );
                                ui.add_space(6.0);
                                for it in &matched_envs {
                                    if let Some(ch) = self.render_env_card(
                                        ui,
                                        &it.var,
                                        &it.label,
                                        &it.about,
                                        &it.baseline,
                                        &it.choices,
                                        locked,
                                    ) {
                                        env_ch = Some((it.var.clone(), ch));
                                    }
                                    ui.add_space(5.0);
                                }
                                let g_choices = vec!["".to_string(), "1".to_string(), "0".to_string()];
                                for &(var, lbl, about, base) in &matched_guards {
                                    if let Some(ch) = self.render_env_card(
                                        ui,
                                        var,
                                        lbl,
                                        about,
                                        base,
                                        &g_choices,
                                        locked,
                                    ) {
                                        env_ch = Some((var.to_string(), ch));
                                    }
                                    ui.add_space(5.0);
                                }
                            });
                            if let Some((var, val)) = env_ch {
                                self.set_env_draft(&var, val, state);
                            }
                        }
                    }
                } else {
                    match self.active_tab {
                        GraphicsSubTab::LaunchEnv => self.render_launch_env_tab(ui, state),
                        GraphicsSubTab::Engine => self.render_engine_quality_tab(ui, state),
                        tab => {
                            if tab == GraphicsSubTab::Display {
                                crate::native_ui::monitor_map::render_monitor_topology_card(
                                    ui, state,
                                );
                                ui.add_space(10.0);
                            }
                            if tab == GraphicsSubTab::Upscaling {
                                self.render_upscaling_header(ui, state);
                            }
                            let tab_items: Vec<SchemaSetting> = self
                                .schema
                                .iter()
                                .filter(|s| {
                                    !s.idle
                                        && !s.dualsense
                                        && Self::classify_tab(s) == tab
                                        && self.matches_setting_filter(s)
                                })
                                .cloned()
                                .collect();
                            if tab_items.is_empty() {
                                if widgets::empty_state(
                                    ui,
                                    if self.modified_only {
                                        "No Modified Settings in This Category"
                                    } else {
                                        "No Settings Loaded"
                                    },
                                    if self.modified_only {
                                        "All keys in this tab are currently at engine defaults."
                                    } else {
                                        "Click Refresh to reload graphics schema."
                                    },
                                    if self.modified_only {
                                        Some("Show All Settings")
                                    } else {
                                        None
                                    },
                                ) {
                                    self.modified_only = false;
                                }
                            } else {
                                for s in &tab_items {
                                    self.render_setting_row(ui, s, false, state);
                                    ui.add_space(6.0);
                                }
                            }
                        }
                    }
                }

                self.render_footer_crosslink(ui, state);
                ui.add_space(16.0);
            });

        self.render_modals(ui.ctx(), state);
    }
}
