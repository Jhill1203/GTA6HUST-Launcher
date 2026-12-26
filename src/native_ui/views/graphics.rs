use crate::core::paths::ConsoleTier;
use crate::core::prefs::{
    ENTITLEMENT_ID_9PLVSSH8849X, ENTITLEMENT_ID_9PN4LLBR8RCH, EntitlementPrefs, LauncherPrefs,
    ULTRAWIDE_LAYOUT_COMPACT_CENTERED, ULTRAWIDE_LAYOUT_FULL_WIDTH,
    normalize_ultrawide_layout_mode,
};
use crate::native_ui::bridge::RpcResponseMsg;
use crate::native_ui::state::{
    DiffConfirmContext, DiffConfirmRequest, DirtyDraft, Route, SharedAppState,
};
use crate::native_ui::theme;
use crate::native_ui::views::LauncherView;
use crate::native_ui::widgets::{self, BadgeTone};
use crate::services::graphics::presets::{
    BUILTIN_PS5_ID, BUILTIN_PS5_PRO_ID, BUILTIN_SERIES_S_ID, BUILTIN_SERIES_X_ID,
    CUSTOM_PRESET_ID,
};
use crate::services::graphics::schema::{
    ApplyWhen, AspectCategory, SAFEZONE_CENTERING_PRESETS, classify_aspect,
    detect_safezone_preset_id, is_supported_custom_resolution, is_wider_than_16_9,
    parse_resolution_wxh,
};
use egui::{
    Align2, Color32, ComboBox, CornerRadius, Frame, Margin, Pos2, Rect, RichText, ScrollArea,
    Stroke, StrokeKind, TextEdit, Ui, Vec2,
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

#[derive(Debug, Clone, Deserialize)]
struct PresetListEntry {
    id: String,
    name: String,
    #[serde(default)]
    tagline: String,
    #[serde(default)]
    builtin: bool,
    #[serde(default)]
    console: String,
}

#[derive(Debug, Clone, Default)]
struct GraphicsDiskState {
    active_preset_id: String,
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
    ultrawide_conflicts: Vec<String>,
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
            "display" | "hdr" | "monitors" | "monitor" | "ultrawide" | "hud" => {
                Some(GraphicsSubTab::Display)
            }
            "upscaling" | "dlss" | "fg" => Some(GraphicsSubTab::Upscaling),
            "camera" | "postfx" | "world" => Some(GraphicsSubTab::Camera),
            "textures" | "shadows" => Some(GraphicsSubTab::Textures),
            "engine" | "engine_rt" | "engine_quality" | "rt" | "untested" => {
                Some(GraphicsSubTab::Engine)
            }
            "env" | "launch_env" | "advanced" => Some(GraphicsSubTab::LaunchEnv),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EngineSection {
    RayTracing,
    LightingAtmospherics,
    ShadowsOcclusion,
    WaterReflections,
    CharactersHairFur,
    VehiclesWeaponsProps,
    FoliageTerrainGeometry,
    TexturesStreaming,
    LodTextureScales,
    GpuPipelineLegacy,
}

const LOD_WORLD_GRASS_KEYS: &[&str] = &["lod_scale", "grass_lod"];
const GPU_PIPELINE_ACTIVE_KEYS: &[&str] = &[
    "async_compute_enabled",
    "transfer_queues_enabled",
    "vrs_enabled",
    "map_msaa",
];
const GPU_LEGACY_NO_READER_KEYS: &[&str] = &[
    "texture_quality",
    "desired_fps",
    "graphics_quality_preset",
    "sharpen_intensity",
];

impl EngineSection {
    const ALL: &'static [EngineSection] = &[
        EngineSection::RayTracing,
        EngineSection::LightingAtmospherics,
        EngineSection::ShadowsOcclusion,
        EngineSection::WaterReflections,
        EngineSection::CharactersHairFur,
        EngineSection::VehiclesWeaponsProps,
        EngineSection::FoliageTerrainGeometry,
        EngineSection::TexturesStreaming,
        EngineSection::LodTextureScales,
        EngineSection::GpuPipelineLegacy,
    ];

    fn title(self) -> &'static str {
        match self {
            EngineSection::RayTracing => "Ray Tracing & Reflections",
            EngineSection::LightingAtmospherics => "Lighting & Atmospherics",
            EngineSection::ShadowsOcclusion => "Shadows & Occlusion",
            EngineSection::WaterReflections => "Water & Reflections",
            EngineSection::CharactersHairFur => "Characters, Hair & Fur",
            EngineSection::VehiclesWeaponsProps => "Vehicles, Weapons & Props",
            EngineSection::FoliageTerrainGeometry => "Foliage, Terrain & Geometry",
            EngineSection::TexturesStreaming => "Textures & Streaming",
            EngineSection::LodTextureScales => "LOD & Texture Distance Scales",
            EngineSection::GpuPipelineLegacy => "GPU Pipeline & Legacy Diagnostics",
        }
    }

    fn pill_label(self) -> &'static str {
        match self {
            EngineSection::RayTracing => "Ray Tracing",
            EngineSection::LightingAtmospherics => "Lighting",
            EngineSection::ShadowsOcclusion => "Shadows",
            EngineSection::WaterReflections => "Water",
            EngineSection::CharactersHairFur => "Characters & Hair",
            EngineSection::VehiclesWeaponsProps => "Vehicles & Props",
            EngineSection::FoliageTerrainGeometry => "Foliage & Terrain",
            EngineSection::TexturesStreaming => "Textures & Stream",
            EngineSection::LodTextureScales => "LOD & Mip Scales",
            EngineSection::GpuPipelineLegacy => "GPU & Legacy",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            EngineSection::RayTracing => {
                "BVH arena, ray-traced GI, mirrors, reflections, and RT shadow cascades."
            }
            EngineSection::LightingAtmospherics => {
                "Scene lighting, volumetrics raymarch, timecycle, subsurface scattering, and SSRO."
            }
            EngineSection::ShadowsOcclusion => {
                "Sun & local shadow cascades, screen-space, height-map, grass, long, and alpha shadows."
            }
            EngineSection::WaterReflections => {
                "Water shader, lighting, surface wave simulation, tessellation, and planar/SSR reflections."
            }
            EngineSection::CharactersHairFur => {
                "Pedestrian & prop texture limits, hair simulation/GPU budget, fur, and damage models."
            }
            EngineSection::VehiclesWeaponsProps => {
                "Vehicle & weapon texture limits, high-detail vehicle count, LOD bias, decals, and particles."
            }
            EngineSection::FoliageTerrainGeometry => {
                "Trees, tessellation, parallax occlusion, deformable surfaces, thin-surface light, and imposters."
            }
            EngineSection::TexturesStreaming => {
                "Texture streamer quality, per-frame mip upgrades, manual mip bias, decor shift, and culling."
            }
            EngineSection::LodTextureScales => {
                "World & grass draw distances plus 13 per-tier texture mip & SLOD distance multipliers."
            }
            EngineSection::GpuPipelineLegacy => {
                "D3D12 async compute, transfer queues, VRS, map MSAA, and legacy no-reader diagnostics."
            }
        }
    }

    fn accent_tone(self) -> BadgeTone {
        match self {
            EngineSection::RayTracing => BadgeTone::Pink,
            EngineSection::LightingAtmospherics => BadgeTone::Gold,
            EngineSection::ShadowsOcclusion => BadgeTone::Violet,
            EngineSection::WaterReflections => BadgeTone::Teal,
            EngineSection::CharactersHairFur => BadgeTone::Pink,
            EngineSection::VehiclesWeaponsProps => BadgeTone::Gold,
            EngineSection::FoliageTerrainGeometry => BadgeTone::Mint,
            EngineSection::TexturesStreaming => BadgeTone::Teal,
            EngineSection::LodTextureScales => BadgeTone::Violet,
            EngineSection::GpuPipelineLegacy => BadgeTone::Neutral,
        }
    }

    fn keys(self) -> &'static [&'static str] {
        match self {
            EngineSection::RayTracing => &[
                "bvh_quality",
                "reflection_quality",
                "global_illumination_quality",
                "mirror_quality",
                "rt_directional_shadows",
                "rt_local_shadows",
                "rt_lod_light_shadows",
                "rt_dynamic_shadows",
            ],
            EngineSection::LightingAtmospherics => &[
                "lighting_quality",
                "volumetrics_quality",
                "volumetrics_lighting_quality",
                "volumetrics_raymarch_resolution_unclamped",
                "timecycle_quality",
                "subsurface_scatter_quality",
                "lens_flares_screen_res_div_exponent",
                "ssro_sample_count",
            ],
            EngineSection::ShadowsOcclusion => &[
                "directional_shadow_quality",
                "local_shadow_quality",
                "directional_screen_space_shadow_quality",
                "world_height_shadow_quality",
                "shadow_alpha_shadow_quality",
                "shadow_alpha_tinted_shadows",
                "shadow_grass_shadows",
                "shadow_long_shadows",
                "shadow_particle_shadows",
            ],
            EngineSection::WaterReflections => &[
                "water_quality",
                "water_lighting_quality",
                "water_simulation_quality",
                "water_surface_wave_sim_quality",
                "water_tessellation_quality",
                "water_reflection_ssr",
                "water_reflection_res_x",
                "water_reflection_res_y",
            ],
            EngineSection::CharactersHairFur => &[
                "ped_max_texture_quality",
                "ped_prop_max_texture_quality",
                "hair_simulation_quality",
                "hair_gpu_memory_budget",
                "fur_display_quality",
                "damage_models_enabled",
            ],
            EngineSection::VehiclesWeaponsProps => &[
                "vehicle_max_texture_quality",
                "vehicle_hd_count",
                "vehicle_lod_bias",
                "weapon_max_texture_quality",
                "decal_quality",
                "particle_quality",
            ],
            EngineSection::FoliageTerrainGeometry => &[
                "tree_quality",
                "tree_tessellation_enabled",
                "tessellation",
                "pom_quality",
                "deepsurface_quality",
                "alpha_transmission",
                "imposter_quality",
            ],
            EngineSection::TexturesStreaming => &[
                "texture_streaming_quality",
                "max_tex_upgrades_per_frame",
                "manual_mip_bias",
                "decoration_resolution_shift",
                "small_cull_threshold",
            ],
            EngineSection::LodTextureScales => &[
                "lod_scale",
                "grass_lod",
                "tex_lod_scale_global",
                "tex_lod_scale_mat_high",
                "tex_lod_scale_mat_med",
                "tex_lod_scale_mat_low",
                "tex_lod_scale_buildings",
                "tex_lod_scale_objects",
                "tex_lod_scale_hd",
                "tex_lod_scale_orphan_hd",
                "tex_lod_scale_lod",
                "tex_lod_scale_slod1",
                "tex_lod_scale_slod2",
                "tex_lod_scale_slod3",
                "tex_lod_scale_slod4",
            ],
            EngineSection::GpuPipelineLegacy => &[
                "async_compute_enabled",
                "transfer_queues_enabled",
                "vrs_enabled",
                "map_msaa",
                "texture_quality",
                "desired_fps",
                "graphics_quality_preset",
                "sharpen_intensity",
            ],
        }
    }

    fn from_key_exact(key: &str) -> Option<Self> {
        for &sec in Self::ALL {
            if sec.keys().iter().any(|&k| k.eq_ignore_ascii_case(key)) {
                return Some(sec);
            }
        }
        None
    }

    fn key_order(self, key: &str) -> usize {
        self.keys()
            .iter()
            .position(|&k| k.eq_ignore_ascii_case(key))
            .unwrap_or(usize::MAX)
    }
}

/// Formats the UI display label for a setting's `"default"` option as `Default (<resolved value>)`,
/// aware of active console tier & NVIDIA DLL presence while keeping stored INI values strictly `"default"`.
fn format_default_option_label(
    key: &str,
    default_display: &str,
    tier: ConsoleTier,
    dlss_dll_present: bool,
) -> String {
    let resolved: String = match key {
        "resolution" => {
            if tier == ConsoleTier::SeriesS {
                "1920x1080".to_string()
            } else {
                "main screen".to_string()
            }
        }
        "upscaler" => {
            if dlss_dll_present {
                "dlss".to_string()
            } else {
                "off".to_string()
            }
        }
        "hdr_paper_white" => "203 nits".to_string(),
        "frame_rate" => "engine 30".to_string(),
        "gamma" => "15 · 2.4".to_string(),
        "taa" => "engine 1".to_string(),
        "motion_blur_limit" => "engine 16".to_string(),
        "motion_blur_scale" => "engine 1".to_string(),
        _ => {
            let trimmed = default_display.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("default") {
                "engine".to_string()
            } else if let Some(inner) = trimmed
                .strip_prefix("engine (")
                .and_then(|s| s.strip_suffix(')'))
            {
                format!("engine {}", inner.trim())
            } else {
                trimmed.replace(['(', ')'], "").trim().to_string()
            }
        }
    };
    let clean = if resolved.is_empty() {
        "engine"
    } else {
        resolved.as_str()
    };
    format!("Default ({clean})")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingConfirm {
    ResetDefaults,
    ApplyPreset,
    DeletePreset,
}

const DLSS_PRESET_LABELS: &[(&str, &str)] = &[
    ("a", "Default (Auto: K/M/L)"),
    ("j", "Preset J (Transformer v1)"),
    ("k", "Preset K (Transformer v2)"),
    ("l", "Preset L (Ultra Performance)"),
    ("m", "Preset M (Performance)"),
];

const RR_PRESET_LABELS: &[(&str, &str)] = &[
    ("a", "Default (Auto: F)"),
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
    presets: Vec<PresetListEntry>,
    active_preset_id: String,
    apply_ps5_env: bool,
    extra_owned_ids_input: String,
    extra_owned_ids_synced: bool,
    schema_loaded: bool,
    state_loaded: bool,
    loading: bool,
    load_error: Option<String>,
    last_loaded_tier: Option<ConsoleTier>,

    // Navigation & filters
    active_tab: GraphicsSubTab,
    search_query: String,
    modified_only: bool,
    open_sections: BTreeSet<EngineSection>,
    engine_section_filter: Option<EngineSection>,
    selected_preset_id: String,

    // Pending unsaved drafts (keyed cleanly per active console tier)
    draft_tier: ConsoleTier,
    draft_settings: BTreeMap<String, String>,
    draft_dlss_preset: Option<String>,
    draft_rr_preset: Option<String>,
    draft_env_overrides: BTreeMap<String, String>,
    draft_lock_larp_rr: Option<bool>,

    // Small native sub-modals & inline custom-resolution state
    custom_res_input: String,
    custom_res_error: Option<String>,
    scroll_to_ultrawide: bool,
    scroll_to_hud: bool,
    save_preset_modal_open: bool,
    save_preset_name: String,
    save_preset_updating_id: Option<String>,
    confirm_action: Option<PendingConfirm>,
}

impl Default for GraphicsView {
    fn default() -> Self {
        let mut open_sections = BTreeSet::new();
        open_sections.insert(EngineSection::RayTracing);
        Self {
            schema: Vec::new(),
            advanced_env: Vec::new(),
            disk: GraphicsDiskState::default(),
            presets: Vec::new(),
            active_preset_id: BUILTIN_SERIES_X_ID.to_string(),
            apply_ps5_env: true,
            extra_owned_ids_input: String::new(),
            extra_owned_ids_synced: false,
            schema_loaded: false,
            state_loaded: false,
            loading: true,
            load_error: None,
            last_loaded_tier: None,
            active_tab: GraphicsSubTab::Display,
            search_query: String::new(),
            modified_only: false,
            open_sections,
            engine_section_filter: None,
            selected_preset_id: String::new(),
            draft_tier: ConsoleTier::SeriesX,
            draft_settings: BTreeMap::new(),
            draft_dlss_preset: None,
            draft_rr_preset: None,
            draft_env_overrides: BTreeMap::new(),
            draft_lock_larp_rr: None,
            custom_res_input: String::new(),
            custom_res_error: None,
            scroll_to_ultrawide: false,
            scroll_to_hud: false,
            save_preset_modal_open: false,
            save_preset_name: String::new(),
            save_preset_updating_id: None,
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
        state.rpc.call(
            "gfx:presets",
            "graphics:list_presets",
            json!({ "console": state.console_tier.as_str() }),
        );
        state.rpc.call("gfx:prefs", "app:get_prefs", json!({}));
        state.refresh_monitors();
    }

    fn classify_tab(s: &SchemaSetting) -> GraphicsSubTab {
        match s.group.as_str() {
            "display" | "hdr" | "display_hdr" => GraphicsSubTab::Display,
            "upscaling" | "framegen" => GraphicsSubTab::Upscaling,
            "camera" | "postfx" | "world" | "overlay" | "camera_postfx_world" => {
                GraphicsSubTab::Camera
            }
            "textures_shadows" => GraphicsSubTab::Textures,
            _ => match s.key.as_str() {
                "resolution" | "display_mode" | "output_size" | "live_vsync" | "frame_rate"
                | "hdr" | "hdr_max_nits" | "hdr_paper_white" | "hdr_shadows"
                | "hdr_highlights" | "hud_scale" | "safezone_min_x" | "safezone_min_y"
                | "loading_art" => GraphicsSubTab::Display,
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

    fn classify_engine_section(s: &SchemaSetting) -> EngineSection {
        EngineSection::from_key_exact(&s.key).unwrap_or(EngineSection::GpuPipelineLegacy)
    }

    fn default_label_for(&self, setting: &SchemaSetting, tier: ConsoleTier) -> String {
        format_default_option_label(
            &setting.key,
            &setting.default_display,
            tier,
            self.disk.dlss_dlls.dlss,
        )
    }

    fn aspect_badge_for_resolution(res: &str) -> Option<(AspectCategory, &'static str, BadgeTone)> {
        if res.eq_ignore_ascii_case("default") || res.trim().is_empty() {
            return None;
        }
        let (w, h) = parse_resolution_wxh(res)?;
        let cat = classify_aspect(w, h);
        let tone = match cat {
            AspectCategory::Standard16x9 => BadgeTone::Neutral,
            AspectCategory::Tall16x10 => BadgeTone::Teal,
            AspectCategory::Ultrawide21x9 => BadgeTone::Violet,
            AspectCategory::SuperUltrawide32x9 => BadgeTone::Pink,
            AspectCategory::Custom => BadgeTone::Gold,
        };
        Some((cat, cat.badge_label(), tone))
    }

    fn format_resolution_option(res: &str) -> String {
        if let Some((cat, lbl, _)) = Self::aspect_badge_for_resolution(res) {
            if cat == AspectCategory::Standard16x9 {
                format!("{res} (16:9)")
            } else {
                format!("{res} ({lbl})")
            }
        } else {
            res.to_string()
        }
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

        let ultrawide_conflicts = val
            .get("ultrawide_conflicts")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        GraphicsDiskState {
            active_preset_id: val
                .get("active_preset_id")
                .and_then(|v| v.as_str())
                .unwrap_or(CUSTOM_PRESET_ID)
                .to_string(),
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
            ultrawide_conflicts,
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
                        .color(theme::text_primary()),
                );
                ui.label(
                    RichText::new(
                        "Edits write settings.ini for next launch; badges show live in-game F10 apply behavior.",
                    )
                    .font(theme::font_body(12.0))
                    .color(theme::text_muted()),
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
                    .hint_text("Search 131 settings, INI keys, or LARP_* vars...")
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

            // Row 2: Reset Defaults + Target Path (single clean row, truncated if long)
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !locked,
                        egui::Button::new(
                            RichText::new("Reset Defaults")
                                .font(theme::font_body(12.0))
                                .color(theme::text_secondary()),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0, theme::border_subtle()))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    self.confirm_action = Some(PendingConfirm::ResetDefaults);
                }

                ui.add_space(6.0);

                // Tier 3: Reserve right-aligned UI Width toggle FIRST so long `Target:` paths truncate
                // cleanly into the remaining middle width without ever overlapping `UI Width:`.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let cur_mode = normalize_ultrawide_layout_mode(
                        &state.prefs.ultrawide_layout_mode,
                    );
                    let mut mode_idx: usize =
                        if cur_mode == ULTRAWIDE_LAYOUT_FULL_WIDTH { 1 } else { 0 };
                    if widgets::segmented_control(
                        ui,
                        &mut mode_idx,
                        &[(0, "Centered 1600px"), (1, "Full-Width UW")],
                        true,
                    ) {
                        let next_mode = if mode_idx == 1 {
                            ULTRAWIDE_LAYOUT_FULL_WIDTH
                        } else {
                            ULTRAWIDE_LAYOUT_COMPACT_CENTERED
                        };
                        state.prefs.ultrawide_layout_mode = next_mode.to_string();
                        if let Ok(val) = serde_json::to_value(&state.prefs) {
                            state.rpc.call(
                                "global:save_layout_prefs",
                                "app:save_prefs",
                                val,
                            );
                        }
                    }
                    ui.label(
                        RichText::new("UI Width:")
                            .font(theme::font_body(11.0))
                            .color(theme::text_muted()),
                    )
                    .on_hover_text(
                        "Centered 1600px prevents over-stretched cards on 21:9 & 32:9 displays; Full-Width UW expands grids to 3–4 columns.",
                    );
                    ui.add_space(8.0);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("Target: {}", self.disk.settings_ini_path))
                                    .font(theme::font_mono(11.0))
                                    .color(theme::text_muted()),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&self.disk.settings_ini_path);
                    });
                });
            });

            // Row 3: F10 Apply-Timing Legend (own full-width row -> zero vertical badge squishing!)
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new("F10 timing:")
                        .font(theme::font_body(11.0))
                        .color(theme::text_muted()),
                );
                widgets::pill_badge(ui, "Live in F10", BadgeTone::Teal);
                widgets::pill_badge(ui, "Reset Pipeline", BadgeTone::Violet);
                widgets::pill_badge(ui, "Restart Required", BadgeTone::Gold);
                widgets::pill_badge(ui, "Start-to-Enable", BadgeTone::Pink);
                widgets::pill_badge(ui, "Env Locked", BadgeTone::Gold);
            });
        });

        ui.add_space(6.0);

        // 5-Way Hardware & Custom Preset Bar (Series S | Series X | PS5 | PS5 Pro | Custom)
        self.render_hardware_preset_bar(ui, state);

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
                    theme::with_alpha(theme::accent_pink(), 48)
                } else {
                    theme::bg_surface_1()
                };
                let stroke = if is_active {
                    Stroke::new(1.2, theme::accent_pink())
                } else {
                    Stroke::new(1.0, theme::border_subtle())
                };
                let text_col = if is_active {
                    theme::text_primary()
                } else {
                    theme::text_secondary()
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

    fn render_hardware_preset_bar(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let locked = state.is_game_running();
        let has_unsaved_gfx = !self.draft_settings.is_empty();
        let effective_active = if has_unsaved_gfx {
            CUSTOM_PRESET_ID
        } else {
            self.active_preset_id.as_str()
        };

        let is_builtin_active = matches!(
            effective_active,
            BUILTIN_SERIES_S_ID | BUILTIN_SERIES_X_ID | BUILTIN_PS5_ID | BUILTIN_PS5_PRO_ID
        );
        let is_custom_active = !is_builtin_active;

        let active_accent = match effective_active {
            BUILTIN_SERIES_S_ID => theme::accent_gold(),
            BUILTIN_SERIES_X_ID => theme::accent_teal(),
            BUILTIN_PS5_ID => theme::accent_violet(),
            BUILTIN_PS5_PRO_ID => theme::accent_pink(),
            _ => theme::accent_coral(),
        };

        let user_presets: Vec<PresetListEntry> = self
            .presets
            .iter()
            .filter(|p| !p.builtin)
            .cloned()
            .collect();

        let matched_user_name = user_presets
            .iter()
            .find(|p| p.id == effective_active)
            .map(|p| p.name.clone());

        let active_tagline = if has_unsaved_gfx {
            "Unsaved graphics edits active — Review Diff & Save or apply a preset below.".to_string()
        } else if let Some(ref uname) = matched_user_name {
            format!("Active saved custom preset: \"{uname}\"")
        } else if let Some(b) = self.presets.iter().find(|p| p.id == effective_active) {
            b.tagline.clone()
        } else {
            "Custom tuning active (diverges from built-in hardware presets) — save as a snapshot on the right.".to_string()
        };

        let mut apply_builtin_id: Option<&'static str> = None;
        let mut do_update_selected = false;

        widgets::accent_card(ui, active_accent, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;

            // Row 1: 5-Way Hardware & Custom Preset Pills + PS5 DualSense/Prompts Env toggle
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new("Preset")
                        .font(theme::font_semibold(12.0))
                        .color(theme::text_secondary()),
                );

                let hw_pills: &[(&str, &str, BadgeTone, &str)] = &[
                    (
                        BUILTIN_SERIES_S_ID,
                        "Series S",
                        BadgeTone::Gold,
                        "Apply Xbox Series S lighter 1080p console baseline (1920x1080 + engine defaults)",
                    ),
                    (
                        BUILTIN_SERIES_X_ID,
                        "Series X",
                        BadgeTone::Teal,
                        "Apply Xbox Series X full native console defaults across all graphics keys",
                    ),
                    (
                        BUILTIN_PS5_ID,
                        "PS5",
                        BadgeTone::Violet,
                        "Apply PlayStation 5 balanced 60 FPS High target (DLSS Quality, High RT/shadows/volumetrics + optional DualSense/PS prompts)",
                    ),
                    (
                        BUILTIN_PS5_PRO_ID,
                        "PS5 Pro",
                        BadgeTone::Pink,
                        "Apply PlayStation 5 Pro Ultra RT + Ray Reconstruction + DLSS Ultra Quality + 125% draw/crowd/traffic + optional DualSense/PS prompts",
                    ),
                ];

                for &(pid, lbl, tone, tip) in hw_pills {
                    let selected = effective_active == pid;
                    let fill = if selected {
                        theme::with_alpha(tone.accent(), 52)
                    } else {
                        theme::bg_surface_2()
                    };
                    let stroke = if selected {
                        Stroke::new(1.3, tone.accent())
                    } else {
                        Stroke::new(1.0, theme::border_subtle())
                    };
                    let txt_col = if selected {
                        theme::text_primary()
                    } else {
                        theme::text_secondary()
                    };
                    let btn = egui::Button::new(
                        RichText::new(if selected {
                            format!("● {lbl}")
                        } else {
                            lbl.to_string()
                        })
                        .font(theme::font_semibold(12.0))
                        .color(txt_col),
                    )
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(14));

                    let resp = ui.add_enabled(!locked, btn).on_hover_text(tip);
                    if resp.clicked() {
                        apply_builtin_id = Some(pid);
                    }
                }

                // 5th Pill: Custom (auto-highlighted when settings diverge or match a user preset)
                let custom_lbl = if has_unsaved_gfx {
                    "● Custom*".to_string()
                } else if let Some(ref uname) = matched_user_name {
                    format!("● Custom: {uname}")
                } else if is_custom_active {
                    "● Custom".to_string()
                } else {
                    "Custom".to_string()
                };
                let custom_fill = if is_custom_active {
                    theme::with_alpha(theme::accent_coral(), 50)
                } else {
                    theme::bg_surface_2()
                };
                let custom_stroke = if is_custom_active {
                    Stroke::new(1.3, theme::accent_coral())
                } else {
                    Stroke::new(1.0, theme::border_subtle())
                };
                let custom_btn = egui::Button::new(
                    RichText::new(custom_lbl)
                        .font(theme::font_semibold(12.0))
                        .color(if is_custom_active {
                            theme::text_primary()
                        } else {
                            theme::text_secondary()
                        }),
                )
                .fill(custom_fill)
                .stroke(custom_stroke)
                .corner_radius(CornerRadius::same(14));
                if ui
                    .add_enabled(!locked, custom_btn)
                    .on_hover_text(
                        "Auto-selected whenever settings diverge from built-ins — click to save current tuning as a Custom preset",
                    )
                    .clicked()
                {
                    self.save_preset_updating_id = None;
                    self.save_preset_name.clear();
                    self.save_preset_modal_open = true;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(!locked, |ui| {
                        ui.checkbox(&mut self.apply_ps5_env, "PS5 Prompts & DualSense")
                            .on_hover_text(
                                "When applying PS5 or PS5 Pro, also set PlayStation prompts (LARP_PROMPTS=playstation), DualSense env flags, and ds_* haptics/speaker defaults.",
                            );
                    });
                });
            });

            // Row 2: Active preset tagline + Custom Snapshot Load / Save / Update / Delete controls
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let has_user_selected = !self.selected_preset_id.is_empty()
                        && user_presets.iter().any(|p| p.id == self.selected_preset_id);

                    if has_user_selected
                        && ui
                            .add_enabled(
                                !locked,
                                egui::Button::new(
                                    RichText::new("Delete")
                                        .font(theme::font_semibold(11.5))
                                        .color(theme::accent_crimson()),
                                )
                                .fill(BadgeTone::Crimson.fill())
                                .stroke(Stroke::new(1.0, BadgeTone::Crimson.border()))
                                .corner_radius(CornerRadius::same(7)),
                            )
                            .clicked()
                    {
                        self.confirm_action = Some(PendingConfirm::DeletePreset);
                    }

                    if has_user_selected
                        && ui
                            .add_enabled(
                                !locked,
                                egui::Button::new(
                                    RichText::new("Update")
                                        .font(theme::font_semibold(11.5))
                                        .color(theme::accent_gold()),
                                )
                                .fill(BadgeTone::Gold.fill())
                                .stroke(Stroke::new(1.0, BadgeTone::Gold.border()))
                                .corner_radius(CornerRadius::same(7)),
                            )
                            .on_hover_text(
                                "Overwrite the selected custom preset with your current on-disk graphics settings",
                            )
                            .clicked()
                    {
                        do_update_selected = true;
                    }

                    if ui
                        .add_enabled(
                            !locked,
                            egui::Button::new(
                                RichText::new("Save New...")
                                    .font(theme::font_semibold(11.5))
                                    .color(theme::text_primary()),
                            )
                            .fill(theme::bg_surface_2())
                            .stroke(Stroke::new(1.0, theme::border_strong()))
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        self.save_preset_updating_id = None;
                        self.save_preset_name.clear();
                        self.save_preset_modal_open = true;
                    }

                    if ui
                        .add_enabled(
                            !locked && has_user_selected,
                            egui::Button::new(
                                RichText::new("Load")
                                    .font(theme::font_semibold(11.5))
                                    .color(theme::accent_teal()),
                            )
                            .fill(BadgeTone::Teal.fill())
                            .stroke(Stroke::new(1.0, BadgeTone::Teal.border()))
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        self.confirm_action = Some(PendingConfirm::ApplyPreset);
                    }

                    let selected_label = user_presets
                        .iter()
                        .find(|p| p.id == self.selected_preset_id)
                        .map(|p| {
                            format!(
                                "{} [{}]",
                                p.name,
                                p.console.to_ascii_uppercase()
                            )
                        })
                        .unwrap_or_else(|| {
                            if user_presets.is_empty() {
                                "No Custom Presets".to_string()
                            } else {
                                format!("Custom Presets ({})...", user_presets.len())
                            }
                        });

                    ui.add_enabled_ui(!locked && !user_presets.is_empty(), |ui| {
                        ComboBox::from_id_salt("gfx_preset_combo")
                            .width(155.0)
                            .selected_text(selected_label)
                            .show_ui(ui, |ui| {
                                for p in &user_presets {
                                    let lbl = format!(
                                        "{} [{}]",
                                        p.name,
                                        p.console.to_ascii_uppercase()
                                    );
                                    ui.selectable_value(
                                        &mut self.selected_preset_id,
                                        p.id.clone(),
                                        lbl,
                                    );
                                }
                            });
                    });

                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&active_tagline)
                                    .font(theme::font_body(11.5))
                                    .color(theme::text_muted()),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&active_tagline);
                    });
                });
            });
        });

        if let Some(bid) = apply_builtin_id {
            self.discard_draft(state);
            let is_ps5 = bid == BUILTIN_PS5_ID || bid == BUILTIN_PS5_PRO_ID;
            state.rpc.call(
                "gfx:apply_preset",
                "graphics:apply_preset",
                json!({
                    "id": bid,
                    "console": state.console_tier.as_str(),
                    "apply_ps5_env": is_ps5 && self.apply_ps5_env,
                }),
            );
        }

        if do_update_selected {
            if let Some(existing) = user_presets.iter().find(|p| p.id == self.selected_preset_id) {
                state.rpc.call(
                    "gfx:save_preset",
                    "graphics:save_preset",
                    json!({
                        "preset_id": existing.id,
                        "name": existing.name,
                        "console": state.console_tier.as_str(),
                        "include_root_presets": true,
                    }),
                );
            }
        }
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
                    theme::border_subtle()
                };
                Frame::new()
                    .fill(theme::bg_surface_1())
                    .stroke(Stroke::new(1.0, border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(col, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(*title)
                                    .font(theme::font_semibold(11.5))
                                    .color(theme::text_primary()),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(*dll)
                                    .font(theme::font_mono(10.0))
                                    .color(theme::text_muted()),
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
                    theme::accent_gold()
                } else {
                    theme::accent_violet()
                },
                |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("DLSS SR Model Preset")
                                .font(theme::font_semibold(12.5))
                                .color(theme::text_primary()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            widgets::pill_badge(ui, "dlss-preset.txt", BadgeTone::Violet);
                        });
                    });
                    ui.label(
                        RichText::new("Auto (\"a\") omits LARP_DLSS_PRESET -> K for DLAA-Bal, M for Perf, L for UPerf.")
                            .font(theme::font_body(11.0))
                            .color(theme::text_muted()),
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
                    theme::accent_gold()
                } else {
                    theme::accent_violet()
                },
                |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("RR Denoiser Model Preset")
                                .font(theme::font_semibold(12.5))
                                .color(theme::text_primary()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            widgets::pill_badge(ui, "rr-preset.txt", BadgeTone::Violet);
                        });
                    });
                    ui.label(
                        RichText::new("Auto (\"a\") omits LARP_DLSS_RR_PRESET so engine selects Preset F cleanly.")
                            .font(theme::font_body(11.0))
                            .color(theme::text_muted()),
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
            widgets::accent_card(&mut cols[2], theme::accent_pink(), |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("PLAY.cmd RR Parity")
                            .font(theme::font_semibold(12.5))
                            .color(theme::text_primary()),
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
                        .color(theme::text_muted()),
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
                if let Some((cat, lbl, tone)) = Self::aspect_badge_for_resolution(&eff_val) {
                    if cat == AspectCategory::Standard16x9 {
                        extra_badges.push(("16:9 Native".to_string(), BadgeTone::Neutral));
                    } else if cat.is_ultrawide() {
                        extra_badges.push((format!("{lbl} Auto-Patch"), tone));
                    } else {
                        extra_badges.push((format!("{lbl} Hosted Patch"), tone));
                    }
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
            theme::border_subtle()
        };

        let left_accent = if dirty {
            Some(theme::accent_gold())
        } else if modified {
            Some(theme::accent_teal())
        } else if setting.key == "reflection_quality" {
            Some(theme::accent_crimson())
        } else {
            None
        };

        let resp = Frame::new()
            .fill(theme::bg_surface_1())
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
                                            theme::text_muted()
                                        } else {
                                            theme::text_primary()
                                        }),
                                );
                                ui.label(
                                    RichText::new(&setting.key)
                                        .font(theme::font_mono(11.0))
                                        .color(theme::text_muted()),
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
                                        .color(theme::text_secondary()),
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
                    let default_lbl = self.default_label_for(setting, state.console_tier);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if (modified || dirty) && !locked {
                            let disk_v = self.disk_value(&setting.key);
                            let tip = if dirty {
                                let disk_disp = if disk_v.eq_ignore_ascii_case("default") {
                                    default_lbl.as_str()
                                } else {
                                    disk_v
                                };
                                format!("Revert to disk ({disk_disp})")
                            } else {
                                format!("Reset to {default_lbl}")
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Reset")
                                            .font(theme::font_body(11.0))
                                            .color(theme::text_muted()),
                                    )
                                    .fill(theme::bg_surface_2())
                                    .stroke(Stroke::new(1.0, theme::border_subtle()))
                                    .corner_radius(CornerRadius::same(6)),
                                )
                                .on_hover_text(tip)
                                .clicked()
                            {
                                next_value = Some(if eff_val.eq_ignore_ascii_case("default") {
                                    disk_v.to_string()
                                } else {
                                    "default".to_string()
                                });
                            }
                        }

                        if let Some(changed_val) = self.render_setting_control(
                            ui,
                            setting,
                            &eff_val,
                            &default_lbl,
                            ctrl_disabled,
                        ) {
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
        default_lbl: &str,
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
            ui.spacing_mut().slider_width = 115.0;

            let mode_lbl = if is_default {
                default_lbl.to_string()
            } else {
                "Custom".to_string()
            };
            let mode_tip = if is_default {
                "Click to switch to a custom value".to_string()
            } else {
                format!("Click to restore {default_lbl}")
            };

            let draw_mode_btn = |ui: &mut Ui| -> Option<String> {
                if ui
                    .add_enabled(
                        !disabled,
                        egui::Button::new(
                            RichText::new(&mode_lbl)
                                .font(theme::font_semibold(11.5))
                                .color(if is_default {
                                    theme::text_secondary()
                                } else {
                                    theme::accent_teal()
                                }),
                        )
                        .fill(if is_default {
                            theme::bg_surface_2()
                        } else {
                            BadgeTone::Teal.fill()
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if is_default {
                                theme::border_strong()
                            } else {
                                BadgeTone::Teal.border()
                            },
                        ))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .on_hover_text(&mode_tip)
                    .clicked()
                {
                    Some(if is_default {
                        def_num.to_string()
                    } else {
                        "default".to_string()
                    })
                } else {
                    None
                }
            };

            let readout = if is_fov {
                format!("{num} deg")
            } else {
                format!("{num} ({:.2})", (num as f32) * 0.0533 + 1.6)
            };

            if ui.layout().main_dir() == egui::Direction::RightToLeft {
                if let Some(v) = draw_mode_btn(ui) {
                    result = Some(v);
                }
                if !is_default {
                    ui.label(
                        RichText::new(&readout)
                            .font(theme::font_mono(11.5))
                            .color(theme::text_primary()),
                    );
                    if ui
                        .add_enabled(
                            !disabled,
                            egui::Slider::new(&mut num, min_v..=max_v).show_value(false),
                        )
                        .changed()
                    {
                        result = Some(num.to_string());
                    }
                }
            } else {
                if !is_default {
                    if ui
                        .add_enabled(
                            !disabled,
                            egui::Slider::new(&mut num, min_v..=max_v).show_value(false),
                        )
                        .changed()
                    {
                        result = Some(num.to_string());
                    }
                    ui.label(
                        RichText::new(&readout)
                            .font(theme::font_mono(11.5))
                            .color(theme::text_primary()),
                    );
                }
                if let Some(v) = draw_mode_btn(ui) {
                    result = Some(v);
                }
            }
            return result;
        }

        // Dedicated interactive float sliders for hud_scale (0.80..=2.00), safezone_min_x/y (0.10..=0.93), and fov_scale (0.50..=2.00)
        if matches!(
            setting.key.as_str(),
            "hud_scale" | "safezone_min_x" | "safezone_min_y" | "fov_scale"
        ) {
            let (min_v, max_v, def_num, step_by, is_safezone) = match setting.key.as_str() {
                "hud_scale" => (0.80_f32, 2.00_f32, 1.00_f32, 0.05_f32, false),
                "fov_scale" => (0.50_f32, 2.00_f32, 1.00_f32, 0.05_f32, false),
                _ => (0.10_f32, 0.93_f32, 0.93_f32, 0.01_f32, true),
            };
            let is_default = eff_val.eq_ignore_ascii_case("default");
            let mut val = if is_default {
                def_num
            } else {
                eff_val.parse::<f32>().unwrap_or(def_num).clamp(min_v, max_v)
            };
            let mut result: Option<String> = None;
            ui.spacing_mut().slider_width = 120.0;

            let mode_lbl = if is_default {
                default_lbl.to_string()
            } else {
                "Custom".to_string()
            };
            let mode_tip = if is_default {
                "Click to switch to a custom value".to_string()
            } else {
                format!("Click to restore {default_lbl}")
            };

            let draw_mode_btn = |ui: &mut Ui| -> Option<String> {
                if ui
                    .add_enabled(
                        !disabled,
                        egui::Button::new(
                            RichText::new(&mode_lbl)
                                .font(theme::font_semibold(11.5))
                                .color(if is_default {
                                    theme::text_secondary()
                                } else {
                                    theme::accent_teal()
                                }),
                        )
                        .fill(if is_default {
                            theme::bg_surface_2()
                        } else {
                            BadgeTone::Teal.fill()
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if is_default {
                                theme::border_strong()
                            } else {
                                BadgeTone::Teal.border()
                            },
                        ))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .on_hover_text(&mode_tip)
                    .clicked()
                {
                    Some(if is_default {
                        format!("{def_num:.2}")
                    } else {
                        "default".to_string()
                    })
                } else {
                    None
                }
            };

            let readout = if is_safezone {
                format!("{val:.2} ({}%)", (val * 100.0).round() as i32)
            } else {
                format!("{val:.2}x")
            };

            if ui.layout().main_dir() == egui::Direction::RightToLeft {
                if let Some(v) = draw_mode_btn(ui) {
                    result = Some(v);
                }
                if !is_default {
                    ui.label(
                        RichText::new(&readout)
                            .font(theme::font_mono(11.5))
                            .color(theme::text_primary()),
                    );
                    if ui
                        .add_enabled(
                            !disabled,
                            egui::Slider::new(&mut val, min_v..=max_v)
                                .step_by(f64::from(step_by))
                                .show_value(false),
                        )
                        .changed()
                    {
                        result = Some(format!("{val:.2}"));
                    }
                }
            } else {
                if !is_default {
                    if ui
                        .add_enabled(
                            !disabled,
                            egui::Slider::new(&mut val, min_v..=max_v)
                                .step_by(f64::from(step_by))
                                .show_value(false),
                        )
                        .changed()
                    {
                        result = Some(format!("{val:.2}"));
                    }
                    ui.label(
                        RichText::new(&readout)
                            .font(theme::font_mono(11.5))
                            .color(theme::text_primary()),
                    );
                }
                if let Some(v) = draw_mode_btn(ui) {
                    result = Some(v);
                }
            }
            return result;
        }

        // Compact 3-state segmented control for off/on switches — always shows full Default (<Value>)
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
            let mut seg_opts = vec![(0, default_lbl), (1, "Off"), (2, "On")];
            if ui.layout().main_dir() == egui::Direction::RightToLeft {
                seg_opts.reverse();
            }
            if widgets::segmented_control(ui, &mut idx, &seg_opts, !disabled) {
                return Some(match idx {
                    1 => "off".to_string(),
                    2 => "on".to_string(),
                    _ => "default".to_string(),
                });
            }
            return None;
        }

        // Compact segmented control for short 2-4 item sets where full Default (<Value>) fits cleanly
        let total_seg_chars: usize =
            default_lbl.len() + setting.choices.iter().map(|c| c.len() + 3).sum::<usize>();
        if setting.choices.len() <= 4
            && setting.key != "resolution"
            && total_seg_chars <= 38
            && setting.choices.iter().all(|c| c.len() <= 7)
        {
            let mut idx: usize = setting
                .choices
                .iter()
                .position(|c| c.eq_ignore_ascii_case(eff_val))
                .map(|i| i + 1)
                .unwrap_or(0);
            let mut opts: Vec<(usize, &str)> = Vec::with_capacity(setting.choices.len() + 1);
            opts.push((0, default_lbl));
            for (i, c) in setting.choices.iter().enumerate() {
                opts.push((i + 1, c.as_str()));
            }
            if ui.layout().main_dir() == egui::Direction::RightToLeft {
                opts.reverse();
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

        // Dropdown ComboBox for longer lists, 4-tier quality tiers, and aspect-grouped resolution
        let selected_text = if eff_val.eq_ignore_ascii_case("default") {
            default_lbl.to_string()
        } else if setting.key == "resolution" {
            Self::format_resolution_option(eff_val)
        } else {
            eff_val.to_string()
        };

        let mut picked: Option<String> = None;
        ui.add_enabled_ui(!disabled, |ui| {
            ComboBox::from_id_salt(("gfx_ctrl", &setting.key))
                .width(230.0)
                .selected_text(selected_text)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(eff_val.eq_ignore_ascii_case("default"), default_lbl)
                        .clicked()
                    {
                        picked = Some("default".to_string());
                    }
                    if setting.key == "resolution" {
                        let groups = [
                            AspectCategory::Standard16x9,
                            AspectCategory::Tall16x10,
                            AspectCategory::Ultrawide21x9,
                            AspectCategory::SuperUltrawide32x9,
                            AspectCategory::Custom,
                        ];
                        for group in groups {
                            let mut matching: Vec<&String> = setting
                                .choices
                                .iter()
                                .filter(|c| {
                                    parse_resolution_wxh(c)
                                        .map(|(w, h)| classify_aspect(w, h) == group)
                                        .unwrap_or(group == AspectCategory::Custom)
                                })
                                .collect();
                            // Sort descending by width then height within each aspect group
                            matching.sort_by(|a, b| {
                                let pa = parse_resolution_wxh(a).unwrap_or((0, 0));
                                let pb = parse_resolution_wxh(b).unwrap_or((0, 0));
                                pb.cmp(&pa)
                            });
                            if matching.is_empty() {
                                continue;
                            }
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(group.group_heading())
                                    .font(theme::font_semibold(10.5))
                                    .color(theme::text_muted()),
                            );
                            for choice in matching {
                                let lbl = Self::format_resolution_option(choice);
                                if ui
                                    .selectable_label(eff_val.eq_ignore_ascii_case(choice), lbl)
                                    .clicked()
                                {
                                    picked = Some(choice.clone());
                                }
                            }
                        }
                        // Preserve any active custom WxH not in the preset dropdown
                        if !eff_val.eq_ignore_ascii_case("default")
                            && !setting
                                .choices
                                .iter()
                                .any(|c| c.eq_ignore_ascii_case(eff_val))
                        {
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new("Active Custom Resolution")
                                    .font(theme::font_semibold(10.5))
                                    .color(theme::accent_gold()),
                            );
                            let lbl = Self::format_resolution_option(eff_val);
                            let _ = ui.selectable_label(true, lbl);
                        }
                    } else {
                        for choice in &setting.choices {
                            if ui
                                .selectable_label(eff_val.eq_ignore_ascii_case(choice), choice)
                                .clicked()
                            {
                                picked = Some(choice.clone());
                            }
                        }
                    }
                });
        });
        picked
    }

    fn render_ultrawide_framing_card(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let locked = state.is_game_running();
        let target_mon = state.monitors.effective_target().cloned();
        let eff_res = self.effective_value("resolution");
        let eff_mode = self.effective_value("display_mode");
        let eff_output = self.effective_value("output_size");
        let eff_loading = self.effective_value("loading_art");
        let uw_env = self.effective_env("LARP_ULTRAWIDE");
        let no_lb_env = self.effective_env("LARP_NO_LETTERBOX");

        let resolved_dims: Option<(u32, u32)> = if eff_res.eq_ignore_ascii_case("default") {
            target_mon
                .as_ref()
                .map(|m| (m.width.max(0) as u32, m.height.max(0) as u32))
        } else {
            parse_resolution_wxh(&eff_res)
        };
        let resolved_cat = resolved_dims.map(|(w, h)| classify_aspect(w, h));
        let is_uw_active = resolved_dims.is_some_and(|(w, h)| is_wider_than_16_9(w, h));
        let uw_disabled = uw_env == "0";
        let accent = if uw_disabled && is_uw_active {
            theme::accent_gold()
        } else if is_uw_active {
            theme::accent_pink()
        } else {
            theme::accent_teal()
        };

        let mut next_setting: Option<(String, String)> = None;
        let mut next_env: Option<(String, String)> = None;

        widgets::accent_card(ui, accent, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;

            // Header + Live Aspect & Target Monitor Status Pills
            ui.horizontal_wrapped(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Ultrawide, Aspect Ratio & Framing")
                                .font(theme::font_display(14.5))
                                .color(theme::text_primary()),
                        );
                        if let Some((cat, lbl, tone)) = Self::aspect_badge_for_resolution(&eff_res)
                        {
                            widgets::pill_badge(ui, &format!("{eff_res} · {lbl}"), tone);
                            if cat.is_ultrawide() && !uw_disabled {
                                widgets::pill_badge(
                                    ui,
                                    "Built-In Hustler Patch",
                                    BadgeTone::Mint,
                                );
                            }
                        } else if let Some(ref m) = target_mon {
                            let mw = m.width.max(0) as u32;
                            let mh = m.height.max(0) as u32;
                            let m_cat = classify_aspect(mw, mh);
                            let m_tone = if m_cat.is_ultrawide() {
                                BadgeTone::Violet
                            } else if m_cat == AspectCategory::Tall16x10 {
                                BadgeTone::Teal
                            } else {
                                BadgeTone::Neutral
                            };
                            widgets::pill_badge(
                                ui,
                                &format!(
                                    "Default · Target #{} {}x{} ({})",
                                    m.index + 1,
                                    m.width,
                                    m.height,
                                    m_cat.badge_label()
                                ),
                                m_tone,
                            );
                        }
                        if uw_disabled {
                            widgets::pill_badge(ui, "LARP_ULTRAWIDE=0", BadgeTone::Gold);
                        }
                    });
                    ui.label(
                        RichText::new(
                            "Native Hustler ultrawide framing for 16:10, 21:9, 32:9 & custom WxH resolutions, cutscene letterboxing, and loading art.",
                        )
                        .font(theme::font_body(11.5))
                        .color(theme::text_secondary()),
                    );
                });
            });

            // Row 1: 1-Click Match Target Monitor + Ultrawide Preset Chips + Custom WxH Input
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                if let Some(ref m) = target_mon {
                    let mw = m.width.max(0) as u32;
                    let mh = m.height.max(0) as u32;
                    let target_wxh = format!("{mw}x{mh}");
                    let supported = is_supported_custom_resolution(mw, mh);
                    let already_matched = eff_res.eq_ignore_ascii_case(&target_wxh);
                    let btn_lbl = format!("Match Monitor #{} ({target_wxh})", m.index + 1);
                    let tip = if !supported {
                        format!(
                            "{target_wxh} exceeds Hustler's hosted 14.4 MP pixel budget (640x360..8192x4320)."
                        )
                    } else if already_matched {
                        format!("Resolution already matches target monitor ({target_wxh}).")
                    } else {
                        format!(
                            "Set resolution = {target_wxh} ({}) to match your selected target display.",
                            classify_aspect(mw, mh).badge_label()
                        )
                    };
                    if ui
                        .add_enabled(
                            !locked && supported && !already_matched,
                            egui::Button::new(
                                RichText::new(btn_lbl)
                                    .font(theme::font_semibold(11.5))
                                    .color(theme::accent_teal()),
                            )
                            .fill(BadgeTone::Teal.fill())
                            .stroke(Stroke::new(1.0, BadgeTone::Teal.border()))
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .on_hover_text(tip)
                        .clicked()
                    {
                        self.custom_res_error = None;
                        next_setting = Some(("resolution".to_string(), target_wxh));
                    }
                }

                for &(res_val, chip_lbl) in &[
                    ("2560x1080", "21:9 1080p"),
                    ("3440x1440", "21:9 1440p"),
                    ("3840x1600", "21:9 1600p"),
                    ("5120x1440", "32:9 DQHD"),
                    ("default", "Auto"),
                ] {
                    let active = eff_res.eq_ignore_ascii_case(res_val);
                    let btn = egui::Button::new(
                        RichText::new(chip_lbl)
                            .font(theme::font_semibold(11.0))
                            .color(if active {
                                theme::text_primary()
                            } else {
                                theme::text_secondary()
                            }),
                    )
                    .fill(if active {
                        theme::with_alpha(theme::accent_pink(), 54)
                    } else {
                        theme::bg_surface_2()
                    })
                    .stroke(Stroke::new(
                        1.0,
                        if active {
                            theme::accent_pink()
                        } else {
                            theme::border_subtle()
                        },
                    ))
                    .corner_radius(CornerRadius::same(7));
                    if ui.add_enabled(!locked, btn).clicked() {
                        self.custom_res_error = None;
                        next_setting = Some(("resolution".to_string(), res_val.to_string()));
                    }
                }

                // Inline Custom WxH Input
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Custom:")
                        .font(theme::font_semibold(11.5))
                        .color(theme::text_muted()),
                );
                let te_resp = ui.add_enabled(
                    !locked,
                    TextEdit::singleline(&mut self.custom_res_input)
                        .hint_text("3840x1200")
                        .desired_width(106.0),
                );
                let submit_custom = ui
                    .add_enabled(
                        !locked && !self.custom_res_input.trim().is_empty(),
                        egui::Button::new(
                            RichText::new("Set WxH")
                                .font(theme::font_semibold(11.5))
                                .color(theme::text_primary()),
                        )
                        .fill(theme::bg_surface_2())
                        .stroke(Stroke::new(1.0, theme::border_strong()))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                    || (te_resp.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                        && !self.custom_res_input.trim().is_empty());

                if submit_custom {
                    let raw = self.custom_res_input.trim();
                    match parse_resolution_wxh(raw) {
                        Some((w, h)) if is_supported_custom_resolution(w, h) => {
                            self.custom_res_error = None;
                            let canon = format!("{w}x{h}");
                            self.custom_res_input = canon.clone();
                            next_setting = Some(("resolution".to_string(), canon));
                        }
                        Some((w, h)) => {
                            let mp = (f64::from(w) * f64::from(h)) / 1_000_000.0;
                            self.custom_res_error = Some(format!(
                                "{w}x{h} ({mp:.2} MP) is outside Hustler's hosted envelope (640x360..8192x4320, <= 14.40 MP)."
                            ));
                        }
                        None => {
                            self.custom_res_error = Some(
                                "Enter width x height as WxH (e.g. 3840x1200 or 2560x1080)."
                                    .to_string(),
                            );
                        }
                    }
                }
            });

            if let Some(ref err) = self.custom_res_error {
                ui.label(
                    RichText::new(err)
                        .font(theme::font_body(11.5))
                        .color(theme::accent_crimson()),
                );
            }

            // Row 2: 2-Column Framing Controls (LARP_ULTRAWIDE, LARP_NO_LETTERBOX, output_size, loading_art)
            ui.columns(2, |cols| {
                // Column 1: Hustler Ultrawide Patch & Cutscene Letterbox Env
                Frame::new()
                    .fill(theme::bg_input())
                    .stroke(Stroke::new(1.0, theme::border_subtle()))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(&mut cols[0], |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 6.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Built-In Ultrawide Patch")
                                    .font(theme::font_semibold(12.0))
                                    .color(theme::text_primary()),
                            )
                            .on_hover_text(
                                "LARP_ULTRAWIDE: enabled automatically for non-16:9 resolutions. Set Force Off (0) only for troubleshooting.",
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let mut idx: usize = if uw_disabled { 1 } else { 0 };
                                    if widgets::segmented_control(
                                        ui,
                                        &mut idx,
                                        &[(1, "Force Off"), (0, "Auto (On)")],
                                        !locked,
                                    ) {
                                        let v = if idx == 1 {
                                            "0".to_string()
                                        } else {
                                            String::new()
                                        };
                                        next_env = Some(("LARP_ULTRAWIDE".to_string(), v));
                                    }
                                },
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Cutscene Letterboxing")
                                    .font(theme::font_semibold(12.0))
                                    .color(theme::text_primary()),
                            )
                            .on_hover_text(
                                "LARP_NO_LETTERBOX: Auto removes 2.39:1 bars on displays wider than 16:9; Always On removes them on 16:9 too; Keep Bars preserves cinematic bars.",
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let mut idx: usize = match no_lb_env.as_str() {
                                        "1" => 1,
                                        "0" => 2,
                                        _ => 0,
                                    };
                                    if widgets::segmented_control(
                                        ui,
                                        &mut idx,
                                        &[(2, "Keep Bars"), (1, "Always Off"), (0, "Auto")],
                                        !locked,
                                    ) {
                                        let v = match idx {
                                            1 => "1".to_string(),
                                            2 => "0".to_string(),
                                            _ => String::new(),
                                        };
                                        next_env = Some(("LARP_NO_LETTERBOX".to_string(), v));
                                    }
                                },
                            );
                        });
                    });

                // Column 2: Window Framing (output_size) & Loading Screen Art (loading_art)
                Frame::new()
                    .fill(theme::bg_input())
                    .stroke(Stroke::new(1.0, theme::border_subtle()))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(&mut cols[1], |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 6.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Window Output Framing")
                                    .font(theme::font_semibold(12.0))
                                    .color(theme::text_primary()),
                            )
                            .on_hover_text(
                                "output_size: Screen (default) preserves aspect ratio without stretching; Picture locks window size to render size.",
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let mut idx: usize =
                                        if eff_output.eq_ignore_ascii_case("screen") {
                                            1
                                        } else if eff_output.eq_ignore_ascii_case("picture") {
                                            2
                                        } else {
                                            0
                                        };
                                    if widgets::segmented_control(
                                        ui,
                                        &mut idx,
                                        &[(2, "Picture"), (1, "Screen"), (0, "Default")],
                                        !locked,
                                    ) {
                                        let v = match idx {
                                            1 => "screen",
                                            2 => "picture",
                                            _ => "default",
                                        };
                                        next_setting =
                                            Some(("output_size".to_string(), v.to_string()));
                                    }
                                },
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Loading Screen Art")
                                    .font(theme::font_semibold(12.0))
                                    .color(theme::text_primary()),
                            )
                            .on_hover_text(
                                "loading_art: Fit keeps 16:9 key art uncropped with pillarboxes; Fill crops slightly to fill 21:9/32:9 edge-to-edge.",
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let mut idx: usize = if eff_loading.eq_ignore_ascii_case("fit")
                                    {
                                        1
                                    } else if eff_loading.eq_ignore_ascii_case("fill") {
                                        2
                                    } else {
                                        0
                                    };
                                    if widgets::segmented_control(
                                        ui,
                                        &mut idx,
                                        &[(2, "Fill"), (1, "Fit"), (0, "Default (Fit)")],
                                        !locked,
                                    ) {
                                        let v = match idx {
                                            1 => "fit",
                                            2 => "fill",
                                            _ => "default",
                                        };
                                        next_setting =
                                            Some(("loading_art".to_string(), v.to_string()));
                                    }
                                },
                            );
                        });
                    });
            });

            // Smart Contextual Guard Banners
            if !self.disk.ultrawide_conflicts.is_empty() {
                widgets::callout_banner(
                    ui,
                    BadgeTone::Gold,
                    "External Ultrawide / HUD Injector Conflict Detected",
                    &format!(
                        "Found {} alongside Hustler's built-in ultrawide & safezone hooks. Double-patching can break HUD scaling or crash on boot — disable or remove the external DLL in Mod Manager.",
                        self.disk.ultrawide_conflicts.join(", ")
                    ),
                    None,
                );
            }

            if uw_disabled && is_uw_active {
                widgets::callout_banner(
                    ui,
                    BadgeTone::Gold,
                    "Built-In Ultrawide Patch Disabled (LARP_ULTRAWIDE = 0)",
                    "An ultrawide resolution is active while LARP_ULTRAWIDE = 0. The engine will fall back to 16:9 pillarboxing or stretched framing until re-enabled.",
                    None,
                );
            } else if eff_mode.eq_ignore_ascii_case("fullscreen")
                && resolved_cat.is_some_and(|c| c.is_ultrawide())
            {
                widgets::callout_banner(
                    ui,
                    BadgeTone::Teal,
                    "Tip: Borderless Mode Recommended for Ultrawide",
                    "Exclusive fullscreen can stretch or clip alt-tabbed ultrawide windows on multi-monitor setups. Borderless (Default) keeps exact pixel-1:1 framing.",
                    None,
                );
            }

            if let Some(ref m) = target_mon {
                let mw = m.width.max(0) as u32;
                let mh = m.height.max(0) as u32;
                if !m.is_primary
                    && eff_res.eq_ignore_ascii_case("default")
                    && is_wider_than_16_9(mw, mh)
                {
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Gold,
                        "Secondary Ultrawide Monitor Selected with Default Resolution",
                        &format!(
                            "Hustler's `resolution = default` probes your primary display size. Click \"Match Monitor #{} ({}x{})\" above so the game renders natively on your ultrawide target.",
                            m.index + 1,
                            m.width,
                            m.height
                        ),
                        None,
                    );
                }
            }

            if let Some((w, h)) = resolved_dims {
                if w >= 5120 {
                    let mp = (f64::from(w) * f64::from(h)) / 1_000_000.0;
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Violet,
                        &format!("High-Pixel Super-Ultrawide / 5K Advisory ({w}x{h} · {mp:.1} MP)"),
                        "5120px+ resolutions increase render-target & RT BVH VRAM demand. DLSS Quality/Balanced + checking LARP_VRAM_BUDGET_MB in Launch Env is recommended.",
                        None,
                    );
                }
            }
        });

        if let Some((k, v)) = next_setting {
            self.set_setting_draft(&k, v, state);
        }
        if let Some((k, v)) = next_env {
            self.set_env_draft(&k, v, state);
        }
    }

    fn render_hud_safezone_card(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let locked = state.is_game_running();
        let eff_hud = self.effective_value("hud_scale");
        let eff_szx = self.effective_value("safezone_min_x");
        let eff_szy = self.effective_value("safezone_min_y");
        let eff_fov = self.effective_value("fov_scale");
        let eff_fpv = self.effective_value("first_person_fov");
        let eff_panel_scale = self.effective_value("panel_scale");
        let eff_panel_side = self.effective_value("panel_side");
        let eff_vignette = self.effective_value("vignette");
        let eff_aim_vig = self.effective_value("aim_vignette");
        let eff_dark_edges = self.effective_value("dark_edges");
        let eff_res = self.effective_value("resolution");

        let active_preset = detect_safezone_preset_id(&eff_szx, &eff_szy);
        let active_preset_label = SAFEZONE_CENTERING_PRESETS
            .iter()
            .find(|(id, _, _, _)| *id == active_preset)
            .map(|(_, lbl, _, _)| *lbl)
            .unwrap_or("Custom Safezone");

        let mut changes: Vec<(String, String)> = Vec::new();

        widgets::accent_card(ui, theme::accent_violet(), |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;

            // Header
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("In-Game HUD, Safezone & FOV Adjustment")
                        .font(theme::font_display(14.5))
                        .color(theme::text_primary()),
                );
                widgets::pill_badge(ui, active_preset_label, BadgeTone::Violet);
                widgets::pill_badge(ui, "Restart Required", BadgeTone::Gold);
            });
            ui.label(
                RichText::new(
                    "Adjust GTA VI's native HUD scale, lower the in-game Display Safe Zone slider floor below 0.93 to center the minimap on 21:9/32:9 displays, and tune camera FOV.",
                )
                .font(theme::font_body(11.5))
                .color(theme::text_secondary()),
            );

            // Row 1: 1-Click Safezone Centering Presets
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                ui.label(
                    RichText::new("HUD Safezone Presets:")
                        .font(theme::font_semibold(11.5))
                        .color(theme::text_muted()),
                );
                for &(pid, plbl, px, py) in SAFEZONE_CENTERING_PRESETS {
                    let is_active = active_preset == pid;
                    let btn = egui::Button::new(
                        RichText::new(plbl)
                            .font(theme::font_semibold(11.5))
                            .color(if is_active {
                                theme::text_primary()
                            } else {
                                theme::text_secondary()
                            }),
                    )
                    .fill(if is_active {
                        theme::with_alpha(theme::accent_violet(), 62)
                    } else {
                        theme::bg_surface_2()
                    })
                    .stroke(Stroke::new(
                        if is_active { 1.2 } else { 1.0 },
                        if is_active {
                            theme::accent_violet()
                        } else {
                            theme::border_subtle()
                        },
                    ))
                    .corner_radius(CornerRadius::same(7));
                    if ui.add_enabled(!locked, btn).clicked() {
                        if pid == "edge" {
                            changes.push(("safezone_min_x".to_string(), "default".to_string()));
                            changes.push(("safezone_min_y".to_string(), "default".to_string()));
                        } else {
                            changes.push(("safezone_min_x".to_string(), px.to_string()));
                            changes.push(("safezone_min_y".to_string(), py.to_string()));
                        }
                    }
                }
                if active_preset == "custom" {
                    widgets::pill_badge(ui, "Custom Margins", BadgeTone::Gold);
                }
            });

            // Row 2: 2-Column Core Sliders + Visual Safezone Preview
            let szx_num = if eff_szx.eq_ignore_ascii_case("default") {
                0.93_f32
            } else {
                eff_szx.parse::<f32>().unwrap_or(0.93).clamp(0.10, 0.93)
            };
            let szy_num = if eff_szy.eq_ignore_ascii_case("default") {
                0.93_f32
            } else {
                eff_szy.parse::<f32>().unwrap_or(0.93).clamp(0.10, 0.93)
            };
            let hud_num = if eff_hud.eq_ignore_ascii_case("default") {
                1.00_f32
            } else {
                eff_hud.parse::<f32>().unwrap_or(1.00).clamp(0.80, 2.00)
            };
            let fov_num = if eff_fov.eq_ignore_ascii_case("default") {
                1.00_f32
            } else {
                eff_fov.parse::<f32>().unwrap_or(1.00).clamp(0.50, 2.00)
            };
            let fpv_num = if eff_fpv.eq_ignore_ascii_case("default") {
                80_i32
            } else {
                eff_fpv.parse::<i32>().unwrap_or(80).clamp(60, 120)
            };

            ui.columns(2, |cols| {
                // Left Col: HUD Scale + Safezone X & Y Sliders
                Frame::new()
                    .fill(theme::bg_input())
                    .stroke(Stroke::new(1.0, theme::border_subtle()))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(&mut cols[0], |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 6.0;
                        ui.spacing_mut().slider_width = 135.0;

                        // HUD Scale
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("In-Game HUD Scale")
                                    .font(theme::font_semibold(12.0))
                                    .color(theme::text_primary()),
                            )
                            .on_hover_text(
                                "hud_scale (0.80–2.00): scales GTA VI's native interface & minimap. Values < 1.0 shrink HUD elements; values > 1.0 enlarge them.",
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if !eff_hud.eq_ignore_ascii_case("default")
                                        && widgets::ghost_button(ui, "1.00x")
                                            .on_hover_text("Reset hud_scale to Default (1.00)")
                                            .clicked()
                                        && !locked
                                    {
                                        changes.push((
                                            "hud_scale".to_string(),
                                            "default".to_string(),
                                        ));
                                    }
                                    ui.label(
                                        RichText::new(format!("{hud_num:.2}x"))
                                            .font(theme::font_mono(11.5))
                                            .color(if eff_hud.eq_ignore_ascii_case("default") {
                                                theme::text_muted()
                                            } else {
                                                theme::accent_teal()
                                            }),
                                    );
                                    let mut v = hud_num;
                                    if ui
                                        .add_enabled(
                                            !locked,
                                            egui::Slider::new(&mut v, 0.80..=2.00)
                                                .step_by(0.05)
                                                .show_value(false),
                                        )
                                        .changed()
                                    {
                                        let next = if (v - 1.0).abs() < 0.005 {
                                            "default".to_string()
                                        } else {
                                            format!("{v:.2}")
                                        };
                                        changes.push(("hud_scale".to_string(), next));
                                    }
                                },
                            );
                        });

                        // Safezone Horizontal Floor
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Safezone Width Floor (X)")
                                    .font(theme::font_semibold(12.0))
                                    .color(theme::text_primary()),
                            )
                            .on_hover_text(
                                "safezone_min_x (0.10–0.93): minimum horizontal span of the in-game Display Safe Zone slider (0.75 for 21:9, 0.50 for 32:9).",
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if !eff_szx.eq_ignore_ascii_case("default")
                                        && widgets::ghost_button(ui, "0.93")
                                            .on_hover_text("Reset safezone_min_x to stock 0.93")
                                            .clicked()
                                        && !locked
                                    {
                                        changes.push((
                                            "safezone_min_x".to_string(),
                                            "default".to_string(),
                                        ));
                                    }
                                    ui.label(
                                        RichText::new(format!("{szx_num:.2}"))
                                            .font(theme::font_mono(11.5))
                                            .color(if eff_szx.eq_ignore_ascii_case("default") {
                                                theme::text_muted()
                                            } else {
                                                theme::accent_violet()
                                            }),
                                    );
                                    let mut v = szx_num;
                                    if ui
                                        .add_enabled(
                                            !locked,
                                            egui::Slider::new(&mut v, 0.10..=0.93)
                                                .step_by(0.01)
                                                .show_value(false),
                                        )
                                        .changed()
                                    {
                                        let next = if (v - 0.93).abs() < 0.005 {
                                            "default".to_string()
                                        } else {
                                            format!("{v:.2}")
                                        };
                                        changes.push(("safezone_min_x".to_string(), next));
                                    }
                                },
                            );
                        });

                        // Safezone Vertical Floor
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Safezone Height Floor (Y)")
                                    .font(theme::font_semibold(12.0))
                                    .color(theme::text_primary()),
                            )
                            .on_hover_text(
                                "safezone_min_y (0.10–0.93): minimum vertical span of the in-game Display Safe Zone slider (0.93 keeps top/bottom edges standard).",
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if !eff_szy.eq_ignore_ascii_case("default")
                                        && widgets::ghost_button(ui, "0.93")
                                            .on_hover_text("Reset safezone_min_y to stock 0.93")
                                            .clicked()
                                        && !locked
                                    {
                                        changes.push((
                                            "safezone_min_y".to_string(),
                                            "default".to_string(),
                                        ));
                                    }
                                    ui.label(
                                        RichText::new(format!("{szy_num:.2}"))
                                            .font(theme::font_mono(11.5))
                                            .color(if eff_szy.eq_ignore_ascii_case("default") {
                                                theme::text_muted()
                                            } else {
                                                theme::accent_violet()
                                            }),
                                    );
                                    let mut v = szy_num;
                                    if ui
                                        .add_enabled(
                                            !locked,
                                            egui::Slider::new(&mut v, 0.10..=0.93)
                                                .step_by(0.01)
                                                .show_value(false),
                                        )
                                        .changed()
                                    {
                                        let next = if (v - 0.93).abs() < 0.005 {
                                            "default".to_string()
                                        } else {
                                            format!("{v:.2}")
                                        };
                                        changes.push(("safezone_min_y".to_string(), next));
                                    }
                                },
                            );
                        });
                    });

                // Right Col: Camera FOV Scale + First-Person FOV + Live Safezone Visual Preview
                Frame::new()
                    .fill(theme::bg_input())
                    .stroke(Stroke::new(1.0, theme::border_subtle()))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(&mut cols[1], |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 6.0;
                        ui.spacing_mut().slider_width = 135.0;

                        // Camera FOV Scale
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Camera FOV Scale")
                                    .font(theme::font_semibold(12.0))
                                    .color(theme::text_primary()),
                            )
                            .on_hover_text(
                                "fov_scale (0.50–2.00): global camera FOV multiplier (works on both 16:9 and ultrawide).",
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if !eff_fov.eq_ignore_ascii_case("default")
                                        && widgets::ghost_button(ui, "1.00x")
                                            .on_hover_text("Reset fov_scale to Default (1.00)")
                                            .clicked()
                                        && !locked
                                    {
                                        changes.push((
                                            "fov_scale".to_string(),
                                            "default".to_string(),
                                        ));
                                    }
                                    ui.label(
                                        RichText::new(format!("{fov_num:.2}x"))
                                            .font(theme::font_mono(11.5))
                                            .color(if eff_fov.eq_ignore_ascii_case("default") {
                                                theme::text_muted()
                                            } else {
                                                theme::accent_teal()
                                            }),
                                    );
                                    let mut v = fov_num;
                                    if ui
                                        .add_enabled(
                                            !locked,
                                            egui::Slider::new(&mut v, 0.50..=2.00)
                                                .step_by(0.05)
                                                .show_value(false),
                                        )
                                        .changed()
                                    {
                                        let next = if (v - 1.0).abs() < 0.005 {
                                            "default".to_string()
                                        } else {
                                            format!("{v:.2}")
                                        };
                                        changes.push(("fov_scale".to_string(), next));
                                    }
                                },
                            );
                        });

                        // First-Person FOV
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("First-Person FOV")
                                    .font(theme::font_semibold(12.0))
                                    .color(theme::text_primary()),
                            )
                            .on_hover_text(
                                "first_person_fov (60–120 deg): on-foot & vehicle first-person camera FOV.",
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if !eff_fpv.eq_ignore_ascii_case("default")
                                        && widgets::ghost_button(ui, "Game")
                                            .on_hover_text("Reset first_person_fov to Default (game)")
                                            .clicked()
                                        && !locked
                                    {
                                        changes.push((
                                            "first_person_fov".to_string(),
                                            "default".to_string(),
                                        ));
                                    }
                                    ui.label(
                                        RichText::new(if eff_fpv.eq_ignore_ascii_case("default") {
                                            "game".to_string()
                                        } else {
                                            format!("{fpv_num}°")
                                        })
                                        .font(theme::font_mono(11.5))
                                        .color(if eff_fpv.eq_ignore_ascii_case("default") {
                                            theme::text_muted()
                                        } else {
                                            theme::accent_teal()
                                        }),
                                    );
                                    let mut v = fpv_num;
                                    if ui
                                        .add_enabled(
                                            !locked,
                                            egui::Slider::new(&mut v, 60..=120).show_value(false),
                                        )
                                        .changed()
                                    {
                                        changes.push((
                                            "first_person_fov".to_string(),
                                            v.to_string(),
                                        ));
                                    }
                                },
                            );
                        });

                        // Compact GPU-Painted HUD Safezone Framing Preview Bar
                        let preview_size = Vec2::new(ui.available_width().max(140.0), 30.0);
                        let (outer_rect, _) =
                            ui.allocate_exact_size(preview_size, egui::Sense::hover());
                        let p = ui.painter();
                        p.rect_filled(outer_rect, CornerRadius::same(5), theme::bg_canvas());
                        p.rect_stroke(
                            outer_rect,
                            CornerRadius::same(5),
                            Stroke::new(1.0, theme::border_strong()),
                            StrokeKind::Inside,
                        );
                        let inner_w = (outer_rect.width() * szx_num).max(28.0);
                        let inner_h = (outer_rect.height() * szy_num).max(12.0);
                        let safe_rect = Rect::from_center_size(
                            outer_rect.center(),
                            Vec2::new(inner_w, inner_h),
                        );
                        p.rect_filled(
                            safe_rect,
                            CornerRadius::same(3),
                            theme::with_alpha(theme::accent_violet(), 44),
                        );
                        p.rect_stroke(
                            safe_rect,
                            CornerRadius::same(3),
                            Stroke::new(1.2, theme::accent_violet()),
                            StrokeKind::Inside,
                        );
                        // Tiny bottom-left minimap anchor marker scaled by hud_scale
                        let mm_w = (14.0 * hud_num.clamp(0.8, 1.5)).min(inner_w * 0.35);
                        let mm_h = (7.0 * hud_num.clamp(0.8, 1.5)).min(inner_h * 0.48);
                        let mm_rect = Rect::from_min_size(
                            Pos2::new(safe_rect.left() + 3.0, safe_rect.bottom() - mm_h - 2.0),
                            Vec2::new(mm_w, mm_h),
                        );
                        p.rect_filled(mm_rect, CornerRadius::same(2), theme::accent_teal());
                        let aspect_tag = Self::aspect_badge_for_resolution(&eff_res)
                            .map(|(_, l, _)| l)
                            .unwrap_or("Monitor");
                        p.text(
                            safe_rect.center(),
                            Align2::CENTER_CENTER,
                            format!(
                                "HUD Safezone {}% × {}% ({aspect_tag})",
                                (szx_num * 100.0).round() as i32,
                                (szy_num * 100.0).round() as i32
                            ),
                            theme::font_mono(9.5),
                            theme::text_primary(),
                        );
                    });
            });

            // Row 3: Clearly Separated Hustler F9 Perf Overlay vs Ultrawide Edge-Cleanup Post-FX
            ui.columns(2, |cols| {
                // Hustler F9 Perf Overlay (Explicitly separated from GTA HUD)
                Frame::new()
                    .fill(theme::bg_canvas())
                    .stroke(Stroke::new(1.0, theme::border_subtle()))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(&mut cols[0], |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 5.0;
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new("Hustler F9 Perf Overlay")
                                    .font(theme::font_semibold(11.5))
                                    .color(theme::text_primary()),
                            );
                            widgets::pill_badge(ui, "Not GTA HUD", BadgeTone::Muted);
                        });
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Scale / Side:")
                                    .font(theme::font_body(11.0))
                                    .color(theme::text_muted()),
                            );
                            ui.add_enabled_ui(!locked, |ui| {
                                ComboBox::from_id_salt("uw_card_panel_scale")
                                    .width(105.0)
                                    .selected_text(
                                        if eff_panel_scale.eq_ignore_ascii_case("default") {
                                            "Default (100%)"
                                        } else {
                                            eff_panel_scale.as_str()
                                        },
                                    )
                                    .show_ui(ui, |ui| {
                                        if ui
                                            .selectable_label(
                                                eff_panel_scale.eq_ignore_ascii_case("default"),
                                                "Default (100%)",
                                            )
                                            .clicked()
                                        {
                                            changes.push((
                                                "panel_scale".to_string(),
                                                "default".to_string(),
                                            ));
                                        }
                                        for c in ["50%", "75%", "100%", "125%", "150%", "200%", "250%"] {
                                            if ui
                                                .selectable_label(
                                                    eff_panel_scale.eq_ignore_ascii_case(c),
                                                    c,
                                                )
                                                .clicked()
                                            {
                                                changes.push((
                                                    "panel_scale".to_string(),
                                                    c.to_string(),
                                                ));
                                            }
                                        }
                                    });
                            });
                            let mut side_idx: usize =
                                if eff_panel_side.eq_ignore_ascii_case("left") {
                                    1
                                } else if eff_panel_side.eq_ignore_ascii_case("right") {
                                    2
                                } else {
                                    0
                                };
                            if widgets::segmented_control(
                                ui,
                                &mut side_idx,
                                &[(0, "Auto"), (1, "Left"), (2, "Right")],
                                !locked,
                            ) {
                                let v = match side_idx {
                                    1 => "left",
                                    2 => "right",
                                    _ => "default",
                                };
                                changes.push(("panel_side".to_string(), v.to_string()));
                            }
                        });
                    });

                // Ultrawide Edge-Cleanup Post-FX (vignette, aim_vignette, dark_edges)
                Frame::new()
                    .fill(theme::bg_canvas())
                    .stroke(Stroke::new(1.0, theme::border_subtle()))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(&mut cols[1], |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 5.0;
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new("Ultrawide Edge-Cleanup Post-FX")
                                    .font(theme::font_semibold(11.5))
                                    .color(theme::text_primary()),
                            );
                            widgets::pill_badge(ui, "Removes Corner Darkening", BadgeTone::Teal);
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                            for &(key, short_lbl, cur_val) in &[
                                ("vignette", "Vignette", eff_vignette.as_str()),
                                ("aim_vignette", "Aim Vignette", eff_aim_vig.as_str()),
                                ("dark_edges", "Dark Edges", eff_dark_edges.as_str()),
                            ] {
                                let is_off = cur_val.eq_ignore_ascii_case("off");
                                let is_on = cur_val.eq_ignore_ascii_case("on");
                                let state_lbl = if is_off {
                                    format!("{short_lbl}: Off")
                                } else if is_on {
                                    format!("{short_lbl}: On")
                                } else {
                                    format!("{short_lbl}: Default")
                                };
                                let btn = egui::Button::new(
                                    RichText::new(state_lbl)
                                        .font(theme::font_semibold(11.0))
                                        .color(if is_off {
                                            theme::accent_teal()
                                        } else {
                                            theme::text_secondary()
                                        }),
                                )
                                .fill(if is_off {
                                    BadgeTone::Teal.fill()
                                } else {
                                    theme::bg_surface_2()
                                })
                                .stroke(Stroke::new(
                                    1.0,
                                    if is_off {
                                        BadgeTone::Teal.border()
                                    } else {
                                        theme::border_subtle()
                                    },
                                ))
                                .corner_radius(CornerRadius::same(6));
                                if ui
                                    .add_enabled(!locked, btn)
                                    .on_hover_text(format!(
                                        "Click to toggle {key} (Default -> Off -> On)"
                                    ))
                                    .clicked()
                                {
                                    let next = if is_off {
                                        "default"
                                    } else {
                                        "off"
                                    };
                                    changes.push((key.to_string(), next.to_string()));
                                }
                            }
                        });
                    });
            });
        });

        for (k, v) in changes {
            self.set_setting_draft(&k, v, state);
        }
    }

    fn render_engine_quality_tab(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        widgets::callout_banner(
            ui,
            BadgeTone::Pink,
            "80 Engine Quality & Ray-Tracing Settings ([untested])",
            "Organized into 10 thematic engine categories overriding Xbox Series X/S defaults. Reflection Quality is flagged Restart Required due to reported live-change crashes in F10.",
            None,
        );
        ui.add_space(6.0);

        let engine_settings: Vec<SchemaSetting> = self
            .schema
            .iter()
            .filter(|s| !s.idle && !s.dualsense && Self::classify_tab(s) == GraphicsSubTab::Engine)
            .cloned()
            .collect();

        let total_engine_count = engine_settings.len();
        let total_engine_modified = engine_settings
            .iter()
            .filter(|s| self.is_key_modified(&s.key))
            .count();

        // Sleek Section Quick-Filter Pill Bar + Expand All / Collapse All
        widgets::surface_card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 7.0;

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Engine Sections")
                        .font(theme::font_semibold(12.5))
                        .color(theme::text_primary()),
                );
                if total_engine_modified > 0 {
                    widgets::pill_badge(
                        ui,
                        &format!("{total_engine_modified} customized"),
                        BadgeTone::Teal,
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::ghost_button(ui, "Collapse All").clicked() {
                        self.open_sections.clear();
                    }
                    if widgets::ghost_button(ui, "Expand All").clicked() {
                        self.engine_section_filter = None;
                        for &sec in EngineSection::ALL {
                            self.open_sections.insert(sec);
                        }
                    }
                    if self.engine_section_filter.is_some()
                        && widgets::ghost_button(ui, "Show All Sections").clicked()
                    {
                        self.engine_section_filter = None;
                    }
                });
            });

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);

                // "All (80)" pill
                let all_active = self.engine_section_filter.is_none();
                let all_btn = egui::Button::new(
                    RichText::new(format!("All ({total_engine_count})"))
                        .font(theme::font_semibold(11.5))
                        .color(if all_active {
                            theme::text_primary()
                        } else {
                            theme::text_secondary()
                        }),
                )
                .fill(if all_active {
                    theme::with_alpha(theme::accent_pink(), 54)
                } else {
                    theme::bg_surface_2()
                })
                .stroke(Stroke::new(
                    if all_active { 1.2 } else { 1.0 },
                    if all_active {
                        theme::accent_pink()
                    } else {
                        theme::border_subtle()
                    },
                ))
                .corner_radius(CornerRadius::same(14));
                if ui.add(all_btn).clicked() {
                    self.engine_section_filter = None;
                }

                // 10 Thematic Section Pills
                for &sec in EngineSection::ALL {
                    let sec_count = engine_settings
                        .iter()
                        .filter(|s| Self::classify_engine_section(s) == sec)
                        .count();
                    let sec_mod = engine_settings
                        .iter()
                        .filter(|s| {
                            Self::classify_engine_section(s) == sec && self.is_key_modified(&s.key)
                        })
                        .count();
                    let sec_dirty = engine_settings
                        .iter()
                        .filter(|s| {
                            Self::classify_engine_section(s) == sec && self.is_key_dirty(&s.key)
                        })
                        .count();
                    let selected = self.engine_section_filter == Some(sec);
                    let lbl = if sec_dirty > 0 {
                        format!("{} ({sec_count}) *", sec.pill_label())
                    } else if sec_mod > 0 {
                        format!("{} ({sec_count} · {sec_mod})", sec.pill_label())
                    } else {
                        format!("{} ({sec_count})", sec.pill_label())
                    };
                    let tone = sec.accent_tone();
                    let (fill, stroke, text_col) = if selected {
                        (
                            tone.fill(),
                            Stroke::new(1.3, tone.accent()),
                            theme::text_primary(),
                        )
                    } else if sec_dirty > 0 {
                        (
                            BadgeTone::Gold.fill(),
                            Stroke::new(1.0, BadgeTone::Gold.border()),
                            theme::accent_gold(),
                        )
                    } else if sec_mod > 0 {
                        (
                            BadgeTone::Teal.fill(),
                            Stroke::new(1.0, BadgeTone::Teal.border()),
                            theme::accent_teal(),
                        )
                    } else {
                        (
                            theme::bg_surface_2(),
                            Stroke::new(1.0, theme::border_subtle()),
                            theme::text_secondary(),
                        )
                    };
                    let btn = egui::Button::new(
                        RichText::new(lbl)
                            .font(theme::font_semibold(11.5))
                            .color(text_col),
                    )
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(14));
                    if ui
                        .add(btn)
                        .on_hover_text(format!("{} — {}", sec.title(), sec.subtitle()))
                        .clicked()
                    {
                        if selected {
                            self.engine_section_filter = None;
                        } else {
                            self.engine_section_filter = Some(sec);
                            self.open_sections.insert(sec);
                        }
                    }
                }
            });
        });

        ui.add_space(6.0);

        let mut rendered_any_section = false;
        for (idx, &sec) in EngineSection::ALL.iter().enumerate() {
            if self.engine_section_filter.is_some_and(|f| f != sec) {
                continue;
            }

            let mut group_all: Vec<&SchemaSetting> = engine_settings
                .iter()
                .filter(|s| Self::classify_engine_section(s) == sec)
                .collect();
            group_all.sort_by_key(|s| sec.key_order(&s.key));

            let filtered: Vec<SchemaSetting> = group_all
                .iter()
                .filter(|s| self.matches_setting_filter(s))
                .map(|s| (*s).clone())
                .collect();

            if self.modified_only && filtered.is_empty() {
                continue;
            }
            rendered_any_section = true;

            let custom_count = group_all
                .iter()
                .filter(|s| self.is_key_modified(&s.key))
                .count();
            let dirty_count = group_all
                .iter()
                .filter(|s| self.is_key_dirty(&s.key))
                .count();
            let is_open = self.open_sections.contains(&sec)
                || self.engine_section_filter == Some(sec)
                || self.modified_only;
            let section_accent = if dirty_count > 0 {
                theme::accent_gold()
            } else if custom_count > 0 {
                theme::accent_teal()
            } else {
                sec.accent_tone().accent()
            };

            widgets::accent_card(ui, section_accent, |ui| {
                ui.set_min_width(ui.available_width());
                let arrow = if is_open { "v" } else { ">" };
                let header_clicked = ui
                    .horizontal(|ui| {
                        let btn = egui::Button::new(
                            RichText::new(format!("{arrow}  {}. {}", idx + 1, sec.title()))
                                .font(theme::font_display(14.5))
                                .color(theme::text_primary()),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE);
                        let resp = ui.add(btn);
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

                ui.label(
                    RichText::new(sec.subtitle())
                        .font(theme::font_body(11.5))
                        .color(theme::text_muted()),
                );

                if header_clicked {
                    if self.open_sections.contains(&sec) {
                        self.open_sections.remove(&sec);
                    } else {
                        self.open_sections.insert(sec);
                    }
                }

                if is_open {
                    ui.add_space(7.0);
                    match sec {
                        EngineSection::LodTextureScales => {
                            self.render_lod_section(ui, &filtered, state);
                        }
                        EngineSection::GpuPipelineLegacy => {
                            self.render_gpu_pipeline_legacy_section(ui, &filtered, state);
                        }
                        _ => {
                            for s in &filtered {
                                self.render_setting_row(ui, s, false, state);
                                ui.add_space(5.0);
                            }
                        }
                    }
                }
            });
            ui.add_space(6.0);
        }

        if !rendered_any_section {
            if widgets::empty_state(
                ui,
                "No Modified Engine Quality Settings",
                "All 80 [untested] Engine Quality & RT settings are currently at engine defaults.",
                Some("Show All Settings"),
            ) {
                self.modified_only = false;
                self.engine_section_filter = None;
            }
        }
    }

    fn render_lod_section(
        &mut self,
        ui: &mut Ui,
        items: &[SchemaSetting],
        state: &mut SharedAppState,
    ) {
        let world_grass: Vec<SchemaSetting> = items
            .iter()
            .filter(|s| {
                LOD_WORLD_GRASS_KEYS
                    .iter()
                    .any(|&k| k.eq_ignore_ascii_case(&s.key))
            })
            .cloned()
            .collect();
        let tex_slod: Vec<SchemaSetting> = items
            .iter()
            .filter(|s| {
                !LOD_WORLD_GRASS_KEYS
                    .iter()
                    .any(|&k| k.eq_ignore_ascii_case(&s.key))
            })
            .cloned()
            .collect();

        if !world_grass.is_empty() {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("World & Grass LOD")
                        .font(theme::font_semibold(12.5))
                        .color(theme::text_primary()),
                );
                widgets::pill_badge(
                    ui,
                    &format!("{} keys", world_grass.len()),
                    BadgeTone::Violet,
                );
                ui.label(
                    RichText::new("Scaled by Draw Distance Scale only when left at Default (engine).")
                        .font(theme::font_body(11.0))
                        .color(theme::text_muted()),
                );
            });
            ui.add_space(4.0);
            self.render_lod_matrix(ui, &world_grass, state);
            ui.add_space(8.0);
        }

        if !tex_slod.is_empty() {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Texture Mip / SLOD Tiers")
                        .font(theme::font_semibold(12.5))
                        .color(theme::text_primary()),
                );
                widgets::pill_badge(ui, &format!("{} keys", tex_slod.len()), BadgeTone::Teal);
                ui.label(
                    RichText::new("Near-to-far texture streaming distance multipliers.")
                        .font(theme::font_body(11.0))
                        .color(theme::text_muted()),
                );
            });
            ui.add_space(4.0);
            self.render_lod_matrix(ui, &tex_slod, state);
        }
    }

    fn render_gpu_pipeline_legacy_section(
        &mut self,
        ui: &mut Ui,
        items: &[SchemaSetting],
        state: &mut SharedAppState,
    ) {
        let active_gpu: Vec<SchemaSetting> = items
            .iter()
            .filter(|s| {
                GPU_PIPELINE_ACTIVE_KEYS
                    .iter()
                    .any(|&k| k.eq_ignore_ascii_case(&s.key))
                    || (!s.no_reader
                        && !GPU_LEGACY_NO_READER_KEYS
                            .iter()
                            .any(|&k| k.eq_ignore_ascii_case(&s.key)))
            })
            .cloned()
            .collect();
        let legacy_no_reader: Vec<SchemaSetting> = items
            .iter()
            .filter(|s| {
                !GPU_PIPELINE_ACTIVE_KEYS
                    .iter()
                    .any(|&k| k.eq_ignore_ascii_case(&s.key))
                    && (s.no_reader
                        || GPU_LEGACY_NO_READER_KEYS
                            .iter()
                            .any(|&k| k.eq_ignore_ascii_case(&s.key)))
            })
            .cloned()
            .collect();

        if !active_gpu.is_empty() {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("D3D12 GPU Pipeline")
                        .font(theme::font_semibold(12.5))
                        .color(theme::text_primary()),
                );
                widgets::pill_badge(
                    ui,
                    &format!("{} keys", active_gpu.len()),
                    BadgeTone::Teal,
                );
            });
            ui.add_space(4.0);
            for s in &active_gpu {
                self.render_setting_row(ui, s, false, state);
                ui.add_space(5.0);
            }
        }

        if !legacy_no_reader.is_empty() {
            ui.add_space(6.0);
            Frame::new()
                .fill(theme::bg_canvas())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Legacy Engine Keys (No Active Reader)")
                                .font(theme::font_semibold(12.5))
                                .color(theme::text_secondary()),
                        );
                        widgets::pill_badge(
                            ui,
                            &format!("{} diagnostic keys", legacy_no_reader.len()),
                            BadgeTone::Muted,
                        );
                    });
                    ui.label(
                        RichText::new("Exposed for settings.ini completeness; no active runtime reader was found for these 4 keys in this Hustler build.")
                            .font(theme::font_body(11.0))
                            .color(theme::text_muted()),
                    );
                    ui.add_space(6.0);
                    for s in &legacy_no_reader {
                        self.render_setting_row(ui, s, false, state);
                        ui.add_space(5.0);
                    }
                });
        }
    }

    fn render_lod_matrix(
        &mut self,
        ui: &mut Ui,
        items: &[SchemaSetting],
        state: &mut SharedAppState,
    ) {
        let locked = state.is_game_running();
        let tier = state.console_tier;
        let mut pending_change: Option<(String, String)> = None;

        let col_count = crate::native_ui::responsive_grid_columns(ui.available_width());
        for chunk in items.chunks(col_count) {
            ui.columns(col_count, |cols| {
                for (col, s) in cols.iter_mut().zip(chunk.iter()) {
                    let eff = self.effective_value(&s.key);
                    let dirty = self.is_key_dirty(&s.key);
                    let modified = self.is_key_modified(&s.key);
                    let def_lbl = self.default_label_for(s, tier);
                    let border = if dirty {
                        BadgeTone::Gold.border()
                    } else if modified {
                        BadgeTone::Teal.border()
                    } else {
                        theme::border_subtle()
                    };
                    Frame::new()
                        .fill(theme::bg_input())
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
                                            .color(theme::text_primary()),
                                    )
                                    .on_hover_text(&s.about);
                                    ui.label(
                                        RichText::new(&s.key)
                                            .font(theme::font_mono(10.0))
                                            .color(theme::text_muted()),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if (modified || dirty)
                                            && !locked
                                            && widgets::ghost_button(ui, "Reset")
                                                .on_hover_text(format!("Reset to {def_lbl}"))
                                                .clicked()
                                        {
                                            pending_change =
                                                Some((s.key.clone(), "default".to_string()));
                                        }
                                        let sel_txt = if eff.eq_ignore_ascii_case("default") {
                                            def_lbl.clone()
                                        } else {
                                            format!("{eff}x")
                                        };
                                        ui.add_enabled_ui(!locked, |ui| {
                                            ComboBox::from_id_salt(("gfx_lod", &s.key))
                                                .width(138.0)
                                                .selected_text(sel_txt)
                                                .show_ui(ui, |ui| {
                                                    if ui
                                                        .selectable_label(
                                                            eff.eq_ignore_ascii_case("default"),
                                                            &def_lbl,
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

    fn render_entitlements_card(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let locked = state.is_game_running();
        let ent = state.prefs.entitlements.clone();
        if !self.extra_owned_ids_synced {
            self.extra_owned_ids_input = ent.extra_owned_ids.join(", ");
            self.extra_owned_ids_synced = true;
        }

        let resolved = ent.resolved_larp_owned();
        let manual_override = self.effective_env("LARP_OWNED");
        let card_accent = if ent.ultimate_edition_enabled && resolved.is_some() {
            theme::accent_gold()
        } else {
            theme::border_strong()
        };

        let mut next_ent: Option<EntitlementPrefs> = None;

        widgets::accent_card(ui, card_accent, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;

            // Header + Master Ultimate Edition Toggle
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Edition & Store Entitlements (LARP_OWNED)")
                                .font(theme::font_display(14.5))
                                .color(theme::text_primary()),
                        );
                        widgets::pill_badge(
                            ui,
                            if ent.ultimate_edition_enabled && resolved.is_some() {
                                "Ultimate Edition"
                            } else {
                                "Standard Edition"
                            },
                            if ent.ultimate_edition_enabled && resolved.is_some() {
                                BadgeTone::Gold
                            } else {
                                BadgeTone::Neutral
                            },
                        );
                        widgets::pill_badge(ui, "Next Launch", BadgeTone::Teal);
                    });
                    ui.label(
                        RichText::new(
                            "Controls LARP_OWNED emitted on launch (PLAY.cmd default: 9PN4LLBR8RCH,9PLVSSH8849X). Disable to launch as Standard Edition.",
                        )
                        .font(theme::font_body(11.5))
                        .color(theme::text_secondary()),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut ult = ent.ultimate_edition_enabled;
                    if widgets::toggle_switch(ui, &mut ult, !locked).changed() {
                        let mut updated = ent.clone();
                        updated.ultimate_edition_enabled = ult;
                        if ult && !updated.pack_9pn4llbr8rch && !updated.pack_9plvssh8849x {
                            updated.pack_9pn4llbr8rch = true;
                            updated.pack_9plvssh8849x = true;
                        }
                        next_ent = Some(updated);
                    }
                    ui.label(
                        RichText::new(if ent.ultimate_edition_enabled {
                            "Ultimate ON"
                        } else {
                            "Standard"
                        })
                        .font(theme::font_semibold(12.0))
                        .color(theme::text_primary()),
                    );
                });
            });

            // Individual Store Pack Toggles (2 Columns)
            ui.columns(2, |cols| {
                // Pack 1: 9PN4LLBR8RCH
                Frame::new()
                    .fill(theme::bg_input())
                    .stroke(Stroke::new(
                        1.0,
                        if ent.ultimate_edition_enabled && ent.pack_9pn4llbr8rch {
                            BadgeTone::Gold.border()
                        } else {
                            theme::border_subtle()
                        },
                    ))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(&mut cols[0], |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Ultimate Pack 1")
                                            .font(theme::font_semibold(12.5))
                                            .color(theme::text_primary()),
                                    );
                                    ui.label(
                                        RichText::new(ENTITLEMENT_ID_9PN4LLBR8RCH)
                                            .font(theme::font_mono(11.0))
                                            .color(theme::accent_gold()),
                                    );
                                });
                                ui.label(
                                    RichText::new(if ent.ultimate_edition_enabled {
                                        "PLAY.cmd baseline Microsoft Store pack ID #1."
                                    } else {
                                        "Paused while Ultimate Edition master toggle is OFF."
                                    })
                                    .font(theme::font_body(11.0))
                                    .color(theme::text_muted()),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let mut p1 =
                                        ent.ultimate_edition_enabled && ent.pack_9pn4llbr8rch;
                                    if widgets::toggle_switch(ui, &mut p1, !locked).changed() {
                                        let mut updated = ent.clone();
                                        updated.pack_9pn4llbr8rch = p1;
                                        if p1 {
                                            updated.ultimate_edition_enabled = true;
                                        } else if !updated.pack_9plvssh8849x {
                                            updated.ultimate_edition_enabled = false;
                                        }
                                        next_ent = Some(updated);
                                    }
                                },
                            );
                        });
                    });

                // Pack 2: 9PLVSSH8849X
                Frame::new()
                    .fill(theme::bg_input())
                    .stroke(Stroke::new(
                        1.0,
                        if ent.ultimate_edition_enabled && ent.pack_9plvssh8849x {
                            BadgeTone::Gold.border()
                        } else {
                            theme::border_subtle()
                        },
                    ))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(&mut cols[1], |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Ultimate Pack 2")
                                            .font(theme::font_semibold(12.5))
                                            .color(theme::text_primary()),
                                    );
                                    ui.label(
                                        RichText::new(ENTITLEMENT_ID_9PLVSSH8849X)
                                            .font(theme::font_mono(11.0))
                                            .color(theme::accent_gold()),
                                    );
                                });
                                ui.label(
                                    RichText::new(if ent.ultimate_edition_enabled {
                                        "PLAY.cmd baseline Microsoft Store pack ID #2."
                                    } else {
                                        "Paused while Ultimate Edition master toggle is OFF."
                                    })
                                    .font(theme::font_body(11.0))
                                    .color(theme::text_muted()),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let mut p2 =
                                        ent.ultimate_edition_enabled && ent.pack_9plvssh8849x;
                                    if widgets::toggle_switch(ui, &mut p2, !locked).changed() {
                                        let mut updated = ent.clone();
                                        updated.pack_9plvssh8849x = p2;
                                        if p2 {
                                            updated.ultimate_edition_enabled = true;
                                        } else if !updated.pack_9pn4llbr8rch {
                                            updated.ultimate_edition_enabled = false;
                                        }
                                        next_ent = Some(updated);
                                    }
                                },
                            );
                        });
                    });
            });

            // Optional Extra Store IDs + Live Resolved LARP_OWNED Preview
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new("Extra Store IDs")
                        .font(theme::font_semibold(11.5))
                        .color(theme::text_secondary()),
                );
                ui.add_enabled(
                    !locked,
                    TextEdit::singleline(&mut self.extra_owned_ids_input)
                        .hint_text("Optional extra IDs, comma-separated")
                        .desired_width(210.0),
                );
                if ui
                    .add_enabled(
                        !locked,
                        egui::Button::new(
                            RichText::new("Apply IDs")
                                .font(theme::font_semibold(11.5))
                                .color(theme::accent_teal()),
                        )
                        .fill(BadgeTone::Teal.fill())
                        .stroke(Stroke::new(1.0, BadgeTone::Teal.border()))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    let mut updated = ent.clone();
                    updated.extra_owned_ids = self
                        .extra_owned_ids_input
                        .split(',')
                        .map(|s| s.trim().to_ascii_uppercase())
                        .filter(|s| !s.is_empty())
                        .collect();
                    next_ent = Some(updated);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !manual_override.is_empty() {
                        widgets::pill_badge(
                            ui,
                            &format!("Manual Override: LARP_OWNED={manual_override}"),
                            BadgeTone::Gold,
                        );
                    } else if let Some(ref val) = resolved {
                        widgets::pill_badge(ui, &format!("LARP_OWNED={val}"), BadgeTone::Mint);
                    } else {
                        widgets::pill_badge(
                            ui,
                            "LARP_OWNED omitted (Standard Edition)",
                            BadgeTone::Muted,
                        );
                    }
                });
            });
        });

        if let Some(updated) = next_ent {
            state.prefs.entitlements = updated.clone();
            state.rpc.call(
                "gfx:set_entitlements",
                "launch:set_entitlements",
                json!({
                    "ultimate_edition_enabled": updated.ultimate_edition_enabled,
                    "pack_9pn4llbr8rch": updated.pack_9pn4llbr8rch,
                    "pack_9plvssh8849x": updated.pack_9plvssh8849x,
                    "extra_owned_ids": updated.extra_owned_ids,
                }),
            );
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

        // Edition & Store Entitlements (LARP_OWNED) card
        self.render_entitlements_card(ui, state);
        ui.add_space(8.0);

        // Special card: lock_larp_rr_env toggle
        let mut lock_rr = self.effective_lock_larp_rr();
        let lock_dirty = self.draft_lock_larp_rr.is_some();
        widgets::accent_card(
            ui,
            if lock_dirty {
                theme::accent_gold()
            } else if lock_rr {
                theme::accent_teal()
            } else {
                theme::border_strong()
            },
            |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new("Force-Lock Ray Reconstruction via LARP_RR Env")
                                    .font(theme::font_semibold(13.5))
                                    .color(theme::text_primary()),
                            );
                            ui.label(
                                RichText::new("lock_larp_rr_env")
                                    .font(theme::font_mono(11.0))
                                    .color(theme::text_muted()),
                            );
                            widgets::pill_badge(ui, "Next Launch", BadgeTone::Gold);
                            if lock_dirty {
                                widgets::pill_badge(ui, "Unsaved", BadgeTone::Gold);
                            }
                        });
                        ui.label(
                            RichText::new("Default OFF: launcher omits LARP_RR so settings.ini arms RR at boot while staying toggleable OFF live in F10. Enable only to force strict PLAY.cmd env locking.")
                                .font(theme::font_body(12.0))
                                .color(theme::text_secondary()),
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
                            .color(theme::text_secondary()),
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
                            .color(theme::text_primary()),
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
                let env_cols = crate::native_ui::responsive_grid_columns(ui.available_width());
                for chunk in items.chunks(env_cols) {
                    ui.columns(env_cols, |cols| {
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
                            .color(theme::text_primary()),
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
                let guard_cols = crate::native_ui::responsive_grid_columns(ui.available_width());
                for chunk in guards.chunks(guard_cols) {
                    ui.columns(guard_cols, |cols| {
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
            theme::border_subtle()
        };

        let mut changed: Option<String> = None;
        Frame::new()
            .fill(theme::bg_input())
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
                            .color(theme::accent_teal()),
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
                        .color(theme::text_primary()),
                );
                ui.label(
                    RichText::new(about)
                        .font(theme::font_body(11.5))
                        .color(theme::text_secondary()),
                );
                ui.horizontal(|ui| {
                    let default_env_lbl = format!("Default ({baseline})");
                    let sel_lbl = if eff.is_empty() {
                        default_env_lbl.clone()
                    } else {
                        eff.clone()
                    };
                    ui.add_enabled_ui(!locked, |ui| {
                        ComboBox::from_id_salt(("gfx_env", var))
                            .width(195.0)
                            .selected_text(sel_lbl)
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(eff.is_empty(), &default_env_lbl)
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
                    if overridden
                        && !locked
                        && widgets::ghost_button(ui, "Reset")
                            .on_hover_text(format!("Reset to {default_env_lbl}"))
                            .clicked()
                    {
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
                        .color(theme::text_secondary()),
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
                                let mut payload = json!({
                                    "name": name,
                                    "console": state.console_tier.as_str(),
                                    "include_root_presets": true
                                });
                                if let Some(ref uid) = self.save_preset_updating_id {
                                    payload["preset_id"] = json!(uid);
                                }
                                state.rpc.call(
                                    "gfx:save_preset",
                                    "graphics:save_preset",
                                    payload,
                                );
                                self.save_preset_updating_id = None;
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
                        "Reset all 131 graphics keys in {} back to engine defaults? An automatic backup is created first. DualSense keys and unknown/idle keys are preserved.",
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
                            .color(theme::text_secondary()),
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
            if ss.eq_ignore_ascii_case("ultrawide") {
                self.scroll_to_ultrawide = true;
            } else if ss.eq_ignore_ascii_case("hud") {
                self.scroll_to_hud = true;
            }
            if let Some(tab) = GraphicsSubTab::from_str_opt(ss) {
                self.active_tab = tab;
                if tab == GraphicsSubTab::Engine {
                    self.engine_section_filter = None;
                    self.open_sections.clear();
                    self.open_sections.insert(EngineSection::RayTracing);
                }
            }
        }
        self.request_reload(state, !self.schema_loaded);
    }

    fn on_leave(&mut self, _state: &mut SharedAppState) {
        let has_drafts = !self.draft_settings.is_empty()
            || self.draft_dlss_preset.is_some()
            || self.draft_rr_preset.is_some()
            || !self.draft_env_overrides.is_empty()
            || self.draft_lock_larp_rr.is_some();
        if !has_drafts && !self.save_preset_modal_open && self.confirm_action.is_none() {
            self.schema.clear();
            self.schema.shrink_to_fit();
            self.advanced_env.clear();
            self.advanced_env.shrink_to_fit();
            self.presets.clear();
            self.presets.shrink_to_fit();
            self.disk = GraphicsDiskState::default();
            self.schema_loaded = false;
            self.state_loaded = false;
        }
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
                        if !self.disk.active_preset_id.is_empty() {
                            self.active_preset_id = self.disk.active_preset_id.clone();
                        }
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
                    if let Some(active) = val.get("active_preset_id").and_then(|v| v.as_str()) {
                        self.active_preset_id = active.to_string();
                    }
                    let presets_val = val.get("presets").unwrap_or(val);
                    if let Ok(list) = serde_json::from_value::<Vec<PresetListEntry>>(presets_val.clone())
                    {
                        self.presets = list;
                        if !self.selected_preset_id.is_empty()
                            && !self
                                .presets
                                .iter()
                                .any(|p| !p.builtin && p.id == self.selected_preset_id)
                        {
                            self.selected_preset_id.clear();
                        }
                        if self.selected_preset_id.is_empty() {
                            if let Some(first_user) = self.presets.iter().find(|p| !p.builtin) {
                                self.selected_preset_id = first_user.id.clone();
                            }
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
                        self.extra_owned_ids_input = p.entitlements.extra_owned_ids.join(", ");
                        self.extra_owned_ids_synced = true;
                        state.prefs = p;
                    }
                }
                true
            }
            "gfx:set_entitlements" => {
                match &msg.result {
                    Ok(val) => {
                        if let Some(ent_v) = val.get("entitlements") {
                            if let Ok(ent) = serde_json::from_value::<EntitlementPrefs>(ent_v.clone()) {
                                self.extra_owned_ids_input = ent.extra_owned_ids.join(", ");
                                self.extra_owned_ids_synced = true;
                                state.prefs.entitlements = ent;
                            }
                        }
                        let msg_str = match val.get("resolved_larp_owned").and_then(|v| v.as_str()) {
                            Some(owned) => format!("Next launch will emit LARP_OWNED={owned}."),
                            None => "Standard Edition active — LARP_OWNED will be omitted on launch.".to_string(),
                        };
                        state.push_toast(BadgeTone::Mint, "Edition Updated", msg_str);
                        state.refresh_global_state();
                    }
                    Err(e) => {
                        state.push_toast(BadgeTone::Crimson, "Entitlement Update Failed", &e.message);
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
                        if let Some(active) = val.get("active_preset_id").and_then(|v| v.as_str()) {
                            self.active_preset_id = active.to_string();
                        }
                        let ps5_env = val
                            .get("applied_ps5_env")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let detail = if ps5_env {
                            format!(
                                "Applied \"{name}\" (+ PlayStation DualSense/Prompts env) to {}.",
                                state.console_tier.display_name()
                            )
                        } else {
                            format!(
                                "Applied \"{name}\" to {}.",
                                state.console_tier.display_name()
                            )
                        };
                        state.push_toast(BadgeTone::Mint, "Preset Applied", detail);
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
                    widgets::loading_spinner_row(ui, "Loading 138 graphics schema entries...");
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
                            .color(theme::text_secondary()),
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
                                        .color(theme::text_primary()),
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
                                let uw_top = ui.cursor().top();
                                self.render_ultrawide_framing_card(ui, state);
                                ui.add_space(10.0);
                                let hud_top = ui.cursor().top();
                                self.render_hud_safezone_card(ui, state);
                                let hud_bottom = ui.cursor().top();
                                if self.scroll_to_hud {
                                    let target = Rect::from_min_max(
                                        Pos2::new(ui.min_rect().left(), hud_top),
                                        Pos2::new(ui.min_rect().right(), hud_bottom.max(hud_top + 10.0)),
                                    );
                                    ui.scroll_to_rect(target, Some(egui::Align::TOP));
                                } else if self.scroll_to_ultrawide {
                                    let target = Rect::from_min_max(
                                        Pos2::new(ui.min_rect().left(), uw_top),
                                        Pos2::new(ui.min_rect().right(), hud_bottom.max(uw_top + 10.0)),
                                    );
                                    ui.scroll_to_rect(target, Some(egui::Align::TOP));
                                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::graphics::schema::{SettingPage, build_settings_schema};
    use std::collections::HashSet;

    #[test]
    fn engine_sections_cover_all_80_untested_keys_without_gaps_or_duplicates() {
        assert_eq!(EngineSection::ALL.len(), 10);

        let mut mapped_keys: HashSet<&'static str> = HashSet::new();
        let mut total_entries = 0usize;
        for &sec in EngineSection::ALL {
            for &key in sec.keys() {
                total_entries += 1;
                assert!(
                    mapped_keys.insert(key),
                    "Duplicate key `{key}` mapped in EngineSection::{sec:?}"
                );
            }
        }
        assert_eq!(total_entries, 80, "10 Engine sections must contain exactly 80 keys");

        let schema = build_settings_schema();
        let untested: Vec<_> = schema
            .iter()
            .filter(|s| s.page == SettingPage::Untested)
            .collect();
        assert_eq!(untested.len(), 80);

        for s in &untested {
            let sec = EngineSection::from_key_exact(s.key);
            assert!(
                sec.is_some(),
                "Untested schema key `{}` is missing from all 10 EngineSection buckets",
                s.key
            );
        }

        let schema_keys: HashSet<&str> = untested.iter().map(|s| s.key).collect();
        for &k in &mapped_keys {
            assert!(
                schema_keys.contains(k),
                "EngineSection maps unknown non-untested key `{k}`"
            );
        }

        // Verify Section 9 LOD sub-groups (2 World/Grass + 13 Texture Mip/SLOD = 15)
        let lod_keys = EngineSection::LodTextureScales.keys();
        assert_eq!(lod_keys.len(), 15);
        assert_eq!(LOD_WORLD_GRASS_KEYS.len(), 2);
        for &wk in LOD_WORLD_GRASS_KEYS {
            assert!(lod_keys.contains(&wk));
        }

        // Verify Section 10 GPU Pipeline + Legacy No-Reader sub-groups (4 + 4 = 8)
        let gpu_keys = EngineSection::GpuPipelineLegacy.keys();
        assert_eq!(gpu_keys.len(), 8);
        assert_eq!(GPU_PIPELINE_ACTIVE_KEYS.len(), 4);
        assert_eq!(GPU_LEGACY_NO_READER_KEYS.len(), 4);
        for &ak in GPU_PIPELINE_ACTIVE_KEYS {
            assert!(gpu_keys.contains(&ak));
            assert!(!GPU_LEGACY_NO_READER_KEYS.contains(&ak));
        }
        for &lk in GPU_LEGACY_NO_READER_KEYS {
            assert!(gpu_keys.contains(&lk));
        }
    }

    #[test]
    fn format_default_option_label_formats_every_schema_key_cleanly() {
        let schema = build_settings_schema();
        assert_eq!(schema.len(), 138);

        for s in &schema {
            for tier in [ConsoleTier::SeriesX, ConsoleTier::SeriesS] {
                for dlss in [true, false] {
                    let lbl = format_default_option_label(s.key, s.default_display, tier, dlss);
                    assert!(
                        lbl.starts_with("Default (") && lbl.ends_with(')'),
                        "Key `{}` produced invalid Default label: `{lbl}`",
                        s.key
                    );
                    let inner = &lbl["Default (".len()..lbl.len() - 1];
                    assert!(!inner.trim().is_empty(), "Empty Default inner text for `{}`", s.key);
                    assert!(
                        !inner.contains('(') && !inner.contains(')'),
                        "Nested parentheses in Default label for `{}`: `{lbl}`",
                        s.key
                    );
                }
            }
        }

        // Explicit spot checks for key console-tier / hardware / unit overrides
        assert_eq!(
            format_default_option_label("resolution", "main screen", ConsoleTier::SeriesX, true),
            "Default (main screen)"
        );
        assert_eq!(
            format_default_option_label("resolution", "main screen", ConsoleTier::SeriesS, true),
            "Default (1920x1080)"
        );
        assert_eq!(
            format_default_option_label("display_mode", "borderless", ConsoleTier::SeriesX, true),
            "Default (borderless)"
        );
        assert_eq!(
            format_default_option_label("frame_rate", "engine (30)", ConsoleTier::SeriesX, true),
            "Default (engine 30)"
        );
        assert_eq!(
            format_default_option_label("upscaler", "dlss (when DLL present)", ConsoleTier::SeriesX, true),
            "Default (dlss)"
        );
        assert_eq!(
            format_default_option_label("upscaler", "dlss (when DLL present)", ConsoleTier::SeriesX, false),
            "Default (off)"
        );
        assert_eq!(
            format_default_option_label("upscaler_mode", "quality", ConsoleTier::SeriesX, true),
            "Default (quality)"
        );
        assert_eq!(
            format_default_option_label("upscaler_sharpening", "0.2", ConsoleTier::SeriesX, true),
            "Default (0.2)"
        );
        assert_eq!(
            format_default_option_label("hdr_paper_white", "203", ConsoleTier::SeriesX, true),
            "Default (203 nits)"
        );
        assert_eq!(
            format_default_option_label("sun_shadow_sharpness", "800", ConsoleTier::SeriesX, true),
            "Default (800)"
        );
        assert_eq!(
            format_default_option_label("gamma", "engine (15)", ConsoleTier::SeriesX, true),
            "Default (15 · 2.4)"
        );
        assert_eq!(
            format_default_option_label("first_person_fov", "game", ConsoleTier::SeriesX, true),
            "Default (game)"
        );
        assert_eq!(
            format_default_option_label("bvh_quality", "engine", ConsoleTier::SeriesX, true),
            "Default (engine)"
        );
        assert_eq!(
            format_default_option_label("bvh_quality", "console tier", ConsoleTier::SeriesX, true),
            "Default (console tier)"
        );

        assert_eq!(
            GraphicsSubTab::from_str_opt("engine_rt"),
            Some(GraphicsSubTab::Engine)
        );
        assert_eq!(
            GraphicsSubTab::from_str_opt("monitors"),
            Some(GraphicsSubTab::Display)
        );
    }

    #[test]
    fn aspect_badges_separate_16_10_from_ultrawide_and_classify_new_keys() {
        // 16:10 MUST NOT be mislabeled as Ultrawide
        let (cat10, lbl10, _) = GraphicsView::aspect_badge_for_resolution("2560x1600").unwrap();
        assert_eq!(cat10, AspectCategory::Tall16x10);
        assert_eq!(lbl10, "16:10");
        assert!(!cat10.is_ultrawide());

        let (cat21, lbl21, _) = GraphicsView::aspect_badge_for_resolution("3440x1440").unwrap();
        assert_eq!(cat21, AspectCategory::Ultrawide21x9);
        assert_eq!(lbl21, "21:9 Ultrawide");
        assert!(cat21.is_ultrawide());

        let (cat32, lbl32, _) = GraphicsView::aspect_badge_for_resolution("5120x1440").unwrap();
        assert_eq!(cat32, AspectCategory::SuperUltrawide32x9);
        assert_eq!(lbl32, "32:9 Super-UW");
        assert!(cat32.is_ultrawide());

        assert_eq!(
            GraphicsView::format_resolution_option("1920x1200"),
            "1920x1200 (16:10)"
        );
        assert_eq!(
            GraphicsView::format_resolution_option("3440x1440"),
            "3440x1440 (21:9 Ultrawide)"
        );
    }
}
