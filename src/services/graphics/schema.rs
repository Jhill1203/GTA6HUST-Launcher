use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingPage {
    Picture,
    Untested,
}

impl SettingPage {
    pub const fn section_name(self) -> &'static str {
        match self {
            SettingPage::Picture => "picture",
            SettingPage::Untested => "untested",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplyWhen {
    /// Applies immediately in F10 (edits from launcher apply on next launch).
    Now,
    /// Triggers engine renderer resource rebuild in F10.
    Reset,
    /// Requires game restart to take effect.
    Start,
    /// Must be ON at startup to arm engine hooks; can be toggled OFF live in F10.
    StartToEnable,
}

#[derive(Debug, Clone, Serialize)]
pub struct SettingMeta {
    pub key: &'static str,
    pub page: SettingPage,
    pub section: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    pub choices: Vec<String>,
    pub default_display: &'static str,
    pub when: ApplyWhen,
    pub when_detail: Option<&'static str>,
    pub env_var: Option<&'static str>,
    pub idle: bool,
    pub dualsense: bool,
    pub no_reader: bool,
    pub requires: &'static [&'static str],
    pub warning: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdvancedEnvMeta {
    pub var: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    pub baseline: &'static str,
    pub kind: &'static str,
    pub choices: &'static [&'static str],
}

const SWITCH: &[&str] = &["off", "on"];
const QUALITY: &[&str] = &["low", "medium", "high", "ultra"];
const BVH_QUALITY: &[&str] = &["low", "medium", "high", "ultra", "ultra+"];
const RESOLUTIONS: &[&str] = &[
    "5120x2160",
    "5120x1440",
    "3840x2400",
    "3840x2160",
    "3840x1600",
    "3440x1440",
    "2560x1600",
    "2560x1440",
    "2560x1080",
    "1920x1200",
    "1920x1080",
    "1680x1050",
    "1664x936",
    "1280x800",
    "1280x720",
];
const FRAME_RATES: &[&str] = &[
    "auto", "20", "30", "40", "60", "72", "90", "100", "120", "144", "165", "180", "240", "300",
];
const HDR_MAX_NITS: &[&str] = &["400", "600", "800", "1000", "1200", "1500", "2000", "4000"];
const HDR_PAPER_WHITE: &[&str] = &[
    "80", "100", "120", "150", "180", "203", "250", "300", "400", "500",
];
const HDR_GRADE: &[&str] = &[
    "50%", "60%", "70%", "80%", "90%", "100%", "110%", "120%", "130%", "140%", "150%",
];
const UPSCALER_MODES: &[&str] = &[
    "native",
    "ultra quality",
    "quality",
    "balanced",
    "performance",
    "ultra performance",
];
const SHARPENING_STEPS: &[&str] = &[
    "off", "0.1", "0.2", "0.3", "0.4", "0.5", "0.6", "0.7", "0.8", "0.9", "1",
];
const NR_SCALES: &[&str] = &["100%", "75%", "50%"];
const FG_MODES: &[&str] = &["off", "2x", "3x", "4x"];
const FG_GENERATORS: &[&str] = &["dlss", "fsr", "xess"];
const REFLEX_MODES: &[&str] = &["off", "on", "boost"];
const TEXTURE_DETAILS: &[&str] = &["full", "1 level down", "2 levels down"];
const SUN_SHARPNESS: &[&str] = &[
    "100", "150", "200", "300", "400", "500", "700", "800", "1000", "2000",
];
const SOFT_SHADOWS: &[&str] = &[
    "0%", "5%", "10%", "15%", "20%", "25%", "30%", "35%", "40%", "45%", "50%", "55%", "60%",
    "65%", "70%", "75%", "80%", "85%", "90%", "95%", "100%",
];
const DARKENING_STEPS: &[&str] = &["custom", "0%", "25%", "50%", "75%", "100%"];
const COLOR_TEMP: &[&str] = &[
    "-100%", "-80%", "-60%", "-50%", "-40%", "-30%", "-20%", "-10%", "0%", "+10%", "+20%",
    "+30%", "+40%", "+50%", "+60%", "+80%", "+100%",
];
const DRAW_SCALE: &[&str] = &[
    "20%", "30%", "40%", "50%", "60%", "70%", "80%", "90%", "100%", "125%", "150%",
];
const DENSITY_SCALE: &[&str] = &[
    "0%", "10%", "25%", "40%", "50%", "65%", "75%", "85%", "100%", "125%", "150%",
];
const SCALING_MODES: &[&str] = &[
    "1/1", "1/2", "2/3", "3/4", "4/5", "5/6", "7/8", "9/10", "11/12", "14/15", "29/30",
];
const HUD_SCALES: &[&str] = &[
    "0.80", "0.85", "0.90", "0.95", "1.00", "1.05", "1.10", "1.15", "1.20", "1.25", "1.30",
    "1.40", "1.50", "1.75", "2.00",
];
const SAFEZONE_FLOORS: &[&str] = &[
    "0.10", "0.20", "0.25", "0.30", "0.40", "0.45", "0.50", "0.55", "0.60", "0.65", "0.70",
    "0.75", "0.80", "0.85", "0.90", "0.93",
];
const FOV_SCALES: &[&str] = &[
    "0.50", "0.60", "0.70", "0.80", "0.85", "0.90", "0.95", "1.00", "1.05", "1.10", "1.15",
    "1.20", "1.25", "1.30", "1.40", "1.50", "1.75", "2.00",
];
const LOADING_ART_MODES: &[&str] = &["fit", "fill"];
const PANEL_SCALES: &[&str] = &["50%", "75%", "100%", "125%", "150%", "200%", "250%"];
const HAPTICS_GAIN: &[&str] = &[
    "-12 dB", "-9 dB", "-6 dB", "-3 dB", "0 dB", "+3 dB", "+6 dB", "+9 dB", "+12 dB",
];
const LOD_STD: &[&str] = &["0.25", "0.5", "0.75", "1", "1.5", "2", "4"];
const LOD_MAT_HIGH: &[&str] = &["0.0625", "0.125", "0.1875", "0.25", "0.375", "0.5", "1"];
const LOD_MAT_MED: &[&str] = &["0.125", "0.25", "0.375", "0.5", "0.75", "1", "2"];
const LOD_DISTANT: &[&str] = &["0.5", "1", "1.5", "2", "3", "4", "8"];
const LOD_SLOD1: &[&str] = &["1", "2", "3", "4", "6", "8", "16"];
const LOD_SLOD2: &[&str] = &["2", "4", "6", "8", "12", "16", "32"];
const LOD_SLOD3: &[&str] = &["4", "8", "12", "16", "24", "32", "64"];
const LOD_SLOD4: &[&str] = &["8", "16", "24", "32", "48", "64", "128"];

pub const DLSS_PRESET_CHOICES: &[&str] = &["a", "j", "k", "l", "m"];
pub const RR_PRESET_CHOICES: &[&str] = &["a", "d", "e", "f"];
pub const NATIVE_16_9_RESOLUTIONS: &[&str] = &[
    "3840x2160",
    "2560x1440",
    "1920x1080",
    "1664x936",
    "1280x720",
];
pub const TALL_16_10_RESOLUTIONS: &[&str] = &[
    "3840x2400",
    "2560x1600",
    "1920x1200",
    "1680x1050",
    "1280x800",
];
pub const ULTRAWIDE_21_9_RESOLUTIONS: &[&str] = &["5120x2160", "3840x1600", "3440x1440", "2560x1080"];
pub const SUPER_ULTRAWIDE_32_9_RESOLUTIONS: &[&str] = &["5120x1440"];

/// 1-click Display Safe Zone HUD centering presets `(id, label, min_x, min_y)`.
pub const SAFEZONE_CENTERING_PRESETS: &[(&str, &str, &str, &str)] = &[
    ("edge", "Edge-Anchored (0.93 stock)", "0.93", "0.93"),
    ("uw21", "21:9 Centered (0.75)", "0.75", "0.93"),
    ("uw32", "32:9 16:9-Centered (0.50)", "0.50", "0.93"),
];

pub const CUSTOM_RES_MIN_W: u32 = 640;
pub const CUSTOM_RES_MAX_W: u32 = 8192;
pub const CUSTOM_RES_MIN_H: u32 = 360;
pub const CUSTOM_RES_MAX_H: u32 = 4320;
pub const HOSTED_PIXEL_BUDGET_MAX: u64 = 14_400_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AspectCategory {
    Standard16x9,
    Tall16x10,
    Ultrawide21x9,
    SuperUltrawide32x9,
    Custom,
}

impl AspectCategory {
    pub const fn badge_label(self) -> &'static str {
        match self {
            AspectCategory::Standard16x9 => "16:9",
            AspectCategory::Tall16x10 => "16:10",
            AspectCategory::Ultrawide21x9 => "21:9 Ultrawide",
            AspectCategory::SuperUltrawide32x9 => "32:9 Super-UW",
            AspectCategory::Custom => "Custom Aspect",
        }
    }

    pub const fn group_heading(self) -> &'static str {
        match self {
            AspectCategory::Standard16x9 => "16:9 Standard",
            AspectCategory::Tall16x10 => "16:10 Tall",
            AspectCategory::Ultrawide21x9 => "21:9 Ultrawide",
            AspectCategory::SuperUltrawide32x9 => "32:9 Super-Ultrawide",
            AspectCategory::Custom => "Custom Aspect",
        }
    }

    pub const fn is_ultrawide(self) -> bool {
        matches!(
            self,
            AspectCategory::Ultrawide21x9 | AspectCategory::SuperUltrawide32x9
        )
    }
}

/// Parses a `WxH` string (e.g. `3440x1440` or `3840X1200`) into `(width, height)`.
pub fn parse_resolution_wxh(raw: &str) -> Option<(u32, u32)> {
    let trimmed = raw.trim();
    let (ws, hs) = trimmed.split_once('x').or_else(|| trimmed.split_once('X'))?;
    let w = ws.trim().parse::<u32>().ok()?;
    let h = hs.trim().parse::<u32>().ok()?;
    (w > 0 && h > 0).then_some((w, h))
}

/// Classifies `(width, height)` into canonical display aspect ratio buckets.
pub fn classify_aspect(w: u32, h: u32) -> AspectCategory {
    if w == 0 || h == 0 {
        return AspectCategory::Custom;
    }
    let ratio = f64::from(w) / f64::from(h);
    if (ratio - (16.0 / 9.0)).abs() <= 0.04 {
        AspectCategory::Standard16x9
    } else if (ratio - 1.6).abs() <= 0.04 {
        AspectCategory::Tall16x10
    } else if (2.25..=2.55).contains(&ratio) {
        AspectCategory::Ultrawide21x9
    } else if ratio >= 3.1 {
        AspectCategory::SuperUltrawide32x9
    } else {
        AspectCategory::Custom
    }
}

/// True when `(w, h)` is a wider-than-16:9 display (`w/h > 1.80`, matching Hustler's `w*900 > h*1616` letterbox threshold).
pub fn is_wider_than_16_9(w: u32, h: u32) -> bool {
    h > 0 && u64::from(w) * 900 > u64::from(h) * 1616
}

/// Validates whether `(w, h)` is supported by Hustler's built-in hosted ultrawide pixel envelope
/// (`640..=8192` x `360..=4320` and total render/UI pixel budget <= 14.4M px).
pub fn is_supported_custom_resolution(w: u32, h: u32) -> bool {
    if !(CUSTOM_RES_MIN_W..=CUSTOM_RES_MAX_W).contains(&w)
        || !(CUSTOM_RES_MIN_H..=CUSTOM_RES_MAX_H).contains(&h)
    {
        return false;
    }
    let render_px = u64::from(w) * u64::from(h);
    let wf = f64::from(w);
    let hf = f64::from(h);
    let k = (2160.0 / hf).max(3840.0 / wf).max(1.0).min(16384.0 / wf.max(hf));
    let ui_px = (wf * k * hf * k) as u64;
    let pool_px = if render_px > 3840 * 2160 || ui_px > 6450 * 2700 {
        Some(render_px.max(ui_px))
    } else {
        None
    };
    pool_px.is_none_or(|px| px <= HOSTED_PIXEL_BUDGET_MAX)
}

/// Returns the matching preset ID (`"edge" | "uw21" | "uw32"`) or `"custom"` for `(min_x, min_y)`.
pub fn detect_safezone_preset_id(min_x: &str, min_y: &str) -> &'static str {
    let parse_or = |raw: &str| -> f64 {
        let t = raw.trim();
        if t.is_empty() || t.eq_ignore_ascii_case("default") {
            0.93
        } else {
            t.parse::<f64>().unwrap_or(0.93)
        }
    };
    let x = parse_or(min_x);
    let y = parse_or(min_y);
    for &(id, _, px, py) in SAFEZONE_CENTERING_PRESETS {
        let ex = px.parse::<f64>().unwrap_or(0.93);
        let ey = py.parse::<f64>().unwrap_or(0.93);
        if (x - ex).abs() < 0.005 && (y - ey).abs() < 0.005 {
            return id;
        }
    }
    "custom"
}

/// Series S first-run `settings.ini` template matching `PLAY.cmd:157-161`.
pub const SERIES_S_BOOTSTRAP_INI: &str =
    "; The settings with the Series S. F10 in the game changes them.\n[picture]\nresolution = 1920x1080\n";

fn to_strings(slice: &[&str]) -> Vec<String> {
    slice.iter().map(|s| (*s).to_string()).collect()
}

fn int_range(from: i32, to: i32) -> Vec<String> {
    (from..=to).map(|n| n.to_string()).collect()
}

struct UntestedSpec {
    key: &'static str,
    group: &'static str,
    label: &'static str,
    about: &'static str,
    choices: &'static [&'static str],
    when: ApplyWhen,
    when_detail: Option<&'static str>,
    no_reader: bool,
    warning: Option<&'static str>,
}

/// Complete authoritative schema for all 138 `settings.ini` options verified against
/// `H:\GTA6HUST\source\crates\larp-game\src\settings.rs`.
/// Breakdown: 58 `Page::Picture` (51 Graphics/Ultrawide/HUD/Overlay + 4 DualSense + 3 `idle()`) + 80 `Page::Untested`.
pub fn build_settings_schema() -> Vec<SettingMeta> {
    let mut list = vec![
        // ── Display & HDR (10 keys) ─────────────────────────────────────────
        SettingMeta {
            key: "resolution",
            page: SettingPage::Picture,
            section: "picture",
            group: "display_hdr",
            label: "Resolution",
            about: "Output picture size. Default matches your main screen (or 1920x1080 on fresh Series S). Accepts 16:9, 16:10, 21:9, 32:9 presets or any custom WxH up to 8192x4320 (<= 14.4M px).",
            choices: to_strings(RESOLUTIONS),
            default_display: "main screen",
            when: ApplyWhen::Start,
            when_detail: Some("the title makes its window and back buffers at this size once, at start"),
            env_var: Some("LARP_RESOLUTION"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "display_mode",
            page: SettingPage::Picture,
            section: "picture",
            group: "display_hdr",
            label: "Window mode",
            about: "Borderless fills the monitor with Direct Flip and instant Alt+Tab (default). Windowed uses a movable window frame. Alt+Enter toggles while playing.",
            choices: to_strings(&["borderless", "windowed"]),
            default_display: "borderless",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_DISPLAY_MODE"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "output_size",
            page: SettingPage::Picture,
            section: "picture",
            group: "display_hdr",
            label: "Output size",
            about: "Screen scales the picture inside Hustler preserving aspect for sharper text; Picture lets Windows scale it (default).",
            choices: to_strings(&["picture", "screen"]),
            default_display: "picture",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_OUTPUT_SIZE"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "live_vsync",
            page: SettingPage::Picture,
            section: "picture",
            group: "display_hdr",
            label: "V-Sync",
            about: "On waits for display refresh with no tearing. Half, third, or quarter holds each frame for 2, 3, or 4 refreshes.",
            choices: to_strings(&["off", "on", "half", "third", "quarter"]),
            default_display: "off",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_VSYNC"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "hdr",
            page: SettingPage::Picture,
            section: "picture",
            group: "display_hdr",
            label: "HDR10",
            about: "HDR10 output (BT.2020 PQ). Requires Windows HDR turned on for your display; falls back cleanly to SDR otherwise.",
            choices: to_strings(SWITCH),
            default_display: "off",
            when: ApplyWhen::Start,
            when_detail: Some("the title queries HDR capability once at startup"),
            env_var: Some("LARP_HDR"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: Some("Requires Windows HDR enabled on your active display."),
        },
        SettingMeta {
            key: "hdr_max_nits",
            page: SettingPage::Picture,
            section: "picture",
            group: "display_hdr",
            label: "HDR peak brightness",
            about: "Peak luminance in nits for HDR10 and RenoDX tone mapping. Default uses the display's reported HDR peak.",
            choices: to_strings(HDR_MAX_NITS),
            default_display: "display",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_HDR_MAX_NITS"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &["hdr"],
            warning: None,
        },
        SettingMeta {
            key: "hdr_paper_white",
            page: SettingPage::Picture,
            section: "picture",
            group: "display_hdr",
            label: "HDR paper white",
            about: "Reference white luminance in nits for game midtones and SDR UI on an HDR10 display (default 203).",
            choices: to_strings(HDR_PAPER_WHITE),
            default_display: "203",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_HDR_PAPER_WHITE"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &["hdr"],
            warning: None,
        },
        SettingMeta {
            key: "hdr_shadows",
            page: SettingPage::Picture,
            section: "picture",
            group: "display_hdr",
            label: "HDR shadows",
            about: "RenoDX shadow depth multiplier in HDR10 (100% neutral; lower deepens blacks, higher lifts dark detail).",
            choices: to_strings(HDR_GRADE),
            default_display: "100%",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: None,
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &["hdr"],
            warning: None,
        },
        SettingMeta {
            key: "hdr_highlights",
            page: SettingPage::Picture,
            section: "picture",
            group: "display_hdr",
            label: "HDR highlights",
            about: "RenoDX highlight strength multiplier in HDR10 (100% neutral; scales bright sun, lamps, and specular rolloff).",
            choices: to_strings(HDR_GRADE),
            default_display: "100%",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: None,
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &["hdr"],
            warning: None,
        },
        SettingMeta {
            key: "frame_rate",
            page: SettingPage::Picture,
            section: "picture",
            group: "display_hdr",
            label: "Frame-rate cap",
            about: "Target FPS cap. Auto caps just below your display refresh rate (hz - ceil(hz²/3600)) to stay inside VRR range.",
            choices: to_strings(FRAME_RATES),
            default_display: "engine (30)",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_FRAME_RATE"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },

        // ── Upscaling, DLSS, RR, Neural Rendering, Frame Gen & Latency (11 active + 1 idle) ──
        SettingMeta {
            key: "upscaler",
            page: SettingPage::Picture,
            section: "picture",
            group: "upscaling_dlss",
            label: "Upscaler",
            about: "DLSS uses NVIDIA Super Resolution (or DLAA at native). Off falls back to the game's built-in upscaler.",
            choices: to_strings(&["off", "dlss"]),
            default_display: "dlss (when DLL present)",
            when: ApplyWhen::Reset,
            when_detail: Some("the title makes its renderer's resources again"),
            env_var: Some("LARP_UPSCALER"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &["dll:nvngx_dlss.dll"],
            warning: None,
        },
        SettingMeta {
            key: "upscaler_mode",
            page: SettingPage::Picture,
            section: "picture",
            group: "upscaling_dlss",
            label: "Upscaler mode",
            about: "Internal render scale before DLSS upscaling. Native is DLAA (100%). Quality is 66.7% (1712x960 at 1440p).",
            choices: to_strings(UPSCALER_MODES),
            default_display: "quality",
            when: ApplyWhen::Reset,
            when_detail: Some("the title makes its renderer's resources again"),
            env_var: Some("LARP_UPSCALER_SCALE"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &["upscaler:dlss"],
            warning: None,
        },
        SettingMeta {
            key: "upscaler_sharpening",
            page: SettingPage::Picture,
            section: "picture",
            group: "upscaling_dlss",
            label: "Upscaler sharpening",
            about: "Post-DLSS sharpening strength (off to 1.0) using AMD RCAS or CAS.",
            choices: to_strings(SHARPENING_STEPS),
            default_display: "0.2",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_SHARPENING"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &["upscaler:dlss"],
            warning: None,
        },
        SettingMeta {
            key: "upscaler_sharpener",
            page: SettingPage::Picture,
            section: "picture",
            group: "upscaling_dlss",
            label: "DLSS sharpener",
            about: "Sharpening filter under DLSS: AMD RCAS (anti-ringing + denoise, default) or AMD CAS (contrast-adaptive micro-contrast).",
            choices: to_strings(&["rcas", "cas"]),
            default_display: "rcas",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_SHARPENER"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &["upscaler:dlss"],
            warning: None,
        },
        SettingMeta {
            key: "ray_reconstruction",
            page: SettingPage::Picture,
            section: "picture",
            group: "upscaling_dlss",
            label: "Ray Reconstruction",
            about: "Uses NVIDIA DLSS-RR to denoise ray-traced reflections and shadows. Must be ON at launch to arm reflection/guide hooks; can be toggled OFF live in F10.",
            choices: to_strings(SWITCH),
            default_display: "off",
            when: ApplyWhen::StartToEnable,
            when_detail: Some("must be ON at launch to arm RT hooks; stays unlocked in F10 to disable live"),
            env_var: Some("LARP_RR"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &["upscaler:dlss", "dll:nvngx_dlssd.dll"],
            warning: Some("Synced with rays.txt; launcher omits LARP_RR by default so F10 stays unlocked."),
        },
        SettingMeta {
            key: "neural_rendering",
            page: SettingPage::Picture,
            section: "picture",
            group: "upscaling_dlss",
            label: "Neural Rendering (DLSS 5)",
            about: "RTX 50 series NGX Feature 18 neural pass using NVIDIA-signed nvngx_dlssnr.dll before DLSS-G.",
            choices: to_strings(SWITCH),
            default_display: "off",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_NEURAL_RENDERING"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &["dll:nvngx_dlssnr.dll"],
            warning: Some("RTX 50 series only; auto-disables on interrupted session via %TEMP%\\hustler_dlssnr_ngxf18.marker."),
        },
        SettingMeta {
            key: "neural_rendering_scale",
            page: SettingPage::Picture,
            section: "picture",
            group: "upscaling_dlss",
            label: "Neural Rendering resolution",
            about: "Model working resolution for DLSS 5 Neural Rendering while display resolution stays unchanged.",
            choices: to_strings(NR_SCALES),
            default_display: "100%",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: None,
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &["neural_rendering:on"],
            warning: None,
        },
        SettingMeta {
            key: "frame_generation",
            page: SettingPage::Picture,
            section: "picture",
            group: "upscaling_dlss",
            label: "Frame generation",
            about: "Generates 1, 2, or 3 frames per real frame (2x–4x) via Streamline DLSS-G. 2x requires RTX 40+, 3x/4x requires RTX 50+. Requires DLSS ON and forces Reflex ON.",
            choices: to_strings(FG_MODES),
            default_display: "off",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_FRAME_GENERATION"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &["upscaler:dlss", "dll:sl.interposer.dll"],
            warning: Some("Requires bin\\vise.ini frame_gen_compat = safe and forces Reflex >= on."),
        },
        SettingMeta {
            key: "frame_generator",
            page: SettingPage::Picture,
            section: "picture",
            group: "upscaling_dlss",
            label: "Frame generator",
            about: "Reserved selector (DLSS/FSR/XeSS); currently marked idle in Hustler and preserved untouched.",
            choices: to_strings(FG_GENERATORS),
            default_display: "dlss",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_FRAME_GENERATOR"),
            idle: true,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: Some("Not active in this Hustler build yet (idle); preserved untouched in settings.ini."),
        },
        SettingMeta {
            key: "stay_under_screen",
            page: SettingPage::Picture,
            section: "picture",
            group: "upscaling_dlss",
            label: "Stay under the screen's rate",
            about: "Paces real + generated frames just under display refresh rate (never below 30 real FPS).",
            choices: to_strings(SWITCH),
            default_display: "off",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: None,
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "reflex",
            page: SettingPage::Picture,
            section: "picture",
            group: "upscaling_dlss",
            label: "NVIDIA Reflex",
            about: "Minimizes input latency by pacing game ticks just before GPU submission. Boost keeps GPU clocks high. Forced >= On when Frame Generation is active.",
            choices: to_strings(REFLEX_MODES),
            default_display: "on",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_REFLEX"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &["dll:sl.interposer.dll"],
            warning: None,
        },
        SettingMeta {
            key: "frame_warp",
            page: SettingPage::Picture,
            section: "picture",
            group: "upscaling_dlss",
            label: "Reflex 2 Frame Warp",
            about: "NVIDIA Reflex 2 LateWarp (signed nvngx_latewarp.dll). Pauses safely (BlockedByFg) while DLSS FG is active unless LARP_FRAME_WARP_WITH_FG=1.",
            choices: to_strings(SWITCH),
            default_display: "off",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_FRAME_WARP"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &["dll:nvngx_latewarp.dll"],
            warning: Some("Pauses cleanly while DLSS Frame Generation is enabled unless LARP_FRAME_WARP_WITH_FG=1."),
        },

        // ── Textures & Shadows (4 keys) ─────────────────────────────────────
        SettingMeta {
            key: "sharper_textures",
            page: SettingPage::Picture,
            section: "picture",
            group: "textures_shadows",
            label: "Sharper textures",
            about: "Loads mip levels for full screen resolution rather than upscaler render size and lifts high-speed streaming throttle (uses more VRAM).",
            choices: to_strings(SWITCH),
            default_display: "off",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: None,
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "texture_detail",
            page: SettingPage::Picture,
            section: "picture",
            group: "textures_shadows",
            label: "Texture detail",
            about: "Drops streamed texture mips 1 or 2 levels coarser across all distances to dramatically reduce VRAM usage.",
            choices: to_strings(TEXTURE_DETAILS),
            default_display: "full",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_TEXTURE_DETAIL"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "sun_shadow_sharpness",
            page: SettingPage::Picture,
            section: "picture",
            group: "textures_shadows",
            label: "Sun shadow sharpness",
            about: "Crispness of sun shadow edges in percent (100 = stock soft console sun; 800 = layer default; 2000 = razor sharp).",
            choices: to_strings(SUN_SHARPNESS),
            default_display: "800",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_SUN_SHADOW_SHARPNESS"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "shadow_soft_shadows",
            page: SettingPage::Picture,
            section: "picture",
            group: "textures_shadows",
            label: "Soft shadows",
            about: "Shadow penumbra softness from 0% (Low filter) to 100% (High filter; legacy low/medium/high/ultra auto-normalized).",
            choices: to_strings(SOFT_SHADOWS),
            default_display: "engine",
            when: ApplyWhen::Reset,
            when_detail: Some("the title makes its renderer's resources again"),
            env_var: Some("LARP_SOFT_SHADOWS"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },

        // ── Camera, Post-FX, World & Overlay (21 active + 2 idle) ───────────
        SettingMeta {
            key: "depth_of_field",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Depth of field",
            about: "Out-of-focus blur. Off by default because translated shaders can flicker around bright lights.",
            choices: to_strings(SWITCH),
            default_display: "off",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_DEPTH_OF_FIELD"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: Some("Off by default due to possible flicker around bright light sources."),
        },
        SettingMeta {
            key: "first_person",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "First-person view",
            about: "Switches to first-person camera on foot and while driving (F7 also toggles live).",
            choices: to_strings(SWITCH),
            default_display: "off",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_FIRST_PERSON"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "first_person_fov",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "First-person FOV",
            about: "Base horizontal field of view at 16:9 in whole degrees (60 to 120). Weapon zoom still works.",
            choices: int_range(60, 120),
            default_display: "game",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_FIRST_PERSON_FOV"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "fov_scale",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "World FOV scale",
            about: "Global 3D / third-person camera FOV multiplier (0.50 to 2.00; 1.00 leaves camera unchanged).",
            choices: to_strings(FOV_SCALES),
            default_display: "1.00",
            when: ApplyWhen::Start,
            when_detail: Some("the title's camera FOV hook is patched once, before it runs"),
            env_var: Some("LARP_FOV_SCALE"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "hud_scale",
            page: SettingPage::Picture,
            section: "picture",
            group: "display_hdr",
            label: "HUD & menu scale",
            about: "In-game HUD, minimap, and menu scale (0.80 smaller to 2.00 larger; 1.00 keeps 4K proportions). Hustler auto-expands the UI back-buffer budget below 1.00.",
            choices: to_strings(HUD_SCALES),
            default_display: "1.00",
            when: ApplyWhen::Start,
            when_detail: Some("the title's interface layout is patched once, before it runs"),
            env_var: Some("LARP_HUD_SCALE"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "safezone_min_x",
            page: SettingPage::Picture,
            section: "picture",
            group: "display_hdr",
            label: "HUD safe zone min X",
            about: "Lowers the in-game Display -> Safe Zone horizontal floor from 0.93 (0.75 centers 21:9, 0.50 centers 16:9 HUD on 32:9).",
            choices: to_strings(SAFEZONE_FLOORS),
            default_display: "0.93",
            when: ApplyWhen::Start,
            when_detail: Some("the title's safe zone bounds are patched once, before it runs"),
            env_var: Some("LARP_SAFEZONE_MIN_X"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "safezone_min_y",
            page: SettingPage::Picture,
            section: "picture",
            group: "display_hdr",
            label: "HUD safe zone min Y",
            about: "Lowers the in-game Display -> Safe Zone vertical floor from 0.93 (0.10 to 0.93).",
            choices: to_strings(SAFEZONE_FLOORS),
            default_display: "0.93",
            when: ApplyWhen::Start,
            when_detail: Some("the title's safe zone bounds are patched once, before it runs"),
            env_var: Some("LARP_SAFEZONE_MIN_Y"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "loading_art",
            page: SettingPage::Picture,
            section: "picture",
            group: "display_hdr",
            label: "Loading screen art",
            about: "Non-16:9 loading screen artwork: fit shows full 16:9 art with sidebars (default); fill zooms to cover the whole display.",
            choices: to_strings(LOADING_ART_MODES),
            default_display: "fit",
            when: ApplyWhen::Start,
            when_detail: Some("loading screen scaling is patched once, before it runs"),
            env_var: Some("LARP_LOADING_ART"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "vignette",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Vignette",
            about: "Off removes corner darkening in the final composite.",
            choices: to_strings(SWITCH),
            default_display: "on",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_VIGNETTE"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "aim_vignette",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Aim and speed vignette",
            about: "Experimental (build 1.0.2.1). Off removes dark vignette & exposure drop when aiming or moving fast.",
            choices: to_strings(SWITCH),
            default_display: "on",
            when: ApplyWhen::Start,
            when_detail: Some("the title's code is patched for it once, before it runs"),
            env_var: Some("LARP_AIM_VIGNETTE"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "dark_edges",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Dark screen edges",
            about: "Off removes the top/bottom/side screen edge darkening gradient.",
            choices: to_strings(SWITCH),
            default_display: "on",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_DARK_EDGES"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "heat_haze",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Heat haze",
            about: "Off disables shimmering air distortion over hot surfaces.",
            choices: to_strings(SWITCH),
            default_display: "on",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_HEAT_HAZE"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "darkening_strength",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Screen darkening strength",
            about: "Master strength for dark screen edges and screen overlay. Custom follows their individual switches.",
            choices: to_strings(DARKENING_STEPS),
            default_display: "custom",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_DARKENING_STRENGTH"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "screen_overlay",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Screen overlay",
            about: "Off removes the full-screen composite overlay texture.",
            choices: to_strings(SWITCH),
            default_display: "on",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_SCREEN_OVERLAY"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "lens_flare",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Lens flare",
            about: "Off disables sun and lamp lens flares.",
            choices: to_strings(SWITCH),
            default_display: "on",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_LENS_FLARE"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "color_temperature",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Color temperature",
            about: "Shifts finished scene color cooler (negative / bluer) or warmer (positive / yellower) without tinting UI.",
            choices: to_strings(COLOR_TEMP),
            default_display: "0%",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: None,
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "draw_scale",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Draw distance scale",
            about: "Scales un-overridden lod_scale, grass_lod, and raises small_cull_threshold below 100% to cut CPU draw calls.",
            choices: to_strings(DRAW_SCALE),
            default_display: "100%",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_DRAW_SCALE"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "crowd_density",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Crowd density",
            about: "Scales ambient pedestrian and scenario spawn density live (0% to 150%).",
            choices: to_strings(DENSITY_SCALE),
            default_display: "100%",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_CROWD_DENSITY"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "traffic_density",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Traffic density",
            about: "Scales road and parked vehicle spawn density live (0% to 150%).",
            choices: to_strings(DENSITY_SCALE),
            default_display: "100%",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_TRAFFIC_DENSITY"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "scaling_mode",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Render scale (title's)",
            about: "Reserved title render-scale fraction; currently idle in Hustler (upscaler_mode controls DLSS render scale).",
            choices: to_strings(SCALING_MODES),
            default_display: "engine",
            when: ApplyWhen::Reset,
            when_detail: Some("the title makes its renderer's resources again"),
            env_var: None,
            idle: true,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: Some("Not active in this Hustler build yet (idle); preserved untouched in settings.ini."),
        },
        SettingMeta {
            key: "taa",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Temporal anti-aliasing",
            about: "Title's built-in temporal anti-aliasing (0 = off, 1 = title default, 2 = high).",
            choices: to_strings(&["0", "1", "2"]),
            default_display: "engine (1)",
            when: ApplyWhen::Reset,
            when_detail: Some("the title makes its renderer's resources again"),
            env_var: None,
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "motion_blur",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Motion blur",
            about: "Enables or disables the title's motion blur.",
            choices: to_strings(SWITCH),
            default_display: "engine",
            when: ApplyWhen::Reset,
            when_detail: Some("the title makes its renderer's resources again"),
            env_var: None,
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "motion_blur_limit",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Motion blur limit",
            about: "Maximum pixel length of motion blur trails (title default 16).",
            choices: to_strings(&["4", "8", "12", "16", "24", "32"]),
            default_display: "engine (16)",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: None,
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "motion_blur_scale",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Motion blur scale",
            about: "Strength multiplier on motion blur length (title default 1).",
            choices: to_strings(&["0.25", "0.5", "0.75", "1", "1.5", "2"]),
            default_display: "engine (1)",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: None,
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "gamma",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Gamma",
            about: "Picture gamma (0–30; 15 = 2.4 via gamma × 0.0533 + 1.6).",
            choices: int_range(0, 30),
            default_display: "engine (15)",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: None,
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "sync_interval",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Sync interval",
            about: "Reserved title sync interval; currently idle in Hustler (use live_vsync instead).",
            choices: to_strings(&["1", "2", "3", "4"]),
            default_display: "engine",
            when: ApplyWhen::Reset,
            when_detail: Some("the title makes its renderer's resources again"),
            env_var: None,
            idle: true,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: Some("Not active in this Hustler build yet (idle); use V-Sync (live_vsync)."),
        },
        SettingMeta {
            key: "panel_scale",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "Performance overlay size",
            about: "Scale of the F9 performance overlay and text.",
            choices: to_strings(PANEL_SCALES),
            default_display: "100%",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_PANEL_SCALE"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "panel_side",
            page: SettingPage::Picture,
            section: "picture",
            group: "camera_postfx_world",
            label: "F9 panel side",
            about: "Corner for the F9 performance overlay (top right or top left).",
            choices: to_strings(&["left", "right"]),
            default_display: "right",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_HUD_SIDE"),
            idle: false,
            dualsense: false,
            no_reader: false,
            requires: &[],
            warning: None,
        },

        // ── DualSense keys stored in settings.ini [picture] (4 keys, owned in UI by Controls Lab) ──
        SettingMeta {
            key: "ds_speed_limiter",
            page: SettingPage::Picture,
            section: "picture",
            group: "dualsense",
            label: "DualSense speed limiter",
            about: "Adaptive trigger notch on R2 holding a vehicle at the road speed limit (PlayStation DualSense).",
            choices: to_strings(SWITCH),
            default_display: "on",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_DS_SPEED_LIMITER"),
            idle: false,
            dualsense: true,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "ds_haptics_gain",
            page: SettingPage::Picture,
            section: "picture",
            group: "dualsense",
            label: "DualSense haptics gain",
            about: "Adjusts DualSense USB and Bluetooth Opus haptic actuator gain in decibels (-12 dB to +12 dB).",
            choices: to_strings(HAPTICS_GAIN),
            default_display: "0 dB",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_HAPTICS_GAIN_DB"),
            idle: false,
            dualsense: true,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "ds_speaker",
            page: SettingPage::Picture,
            section: "picture",
            group: "dualsense",
            label: "DualSense speaker",
            about: "Routes phone calls and controller audio to the DualSense speaker (pad, both, or off).",
            choices: to_strings(&["off", "pad", "both"]),
            default_display: "pad",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_DS_SPEAKER"),
            idle: false,
            dualsense: true,
            no_reader: false,
            requires: &[],
            warning: None,
        },
        SettingMeta {
            key: "ds_police_radio",
            page: SettingPage::Picture,
            section: "picture",
            group: "dualsense",
            label: "DualSense police radio",
            about: "Routes police scanner chatter through the DualSense controller speaker when speaker is enabled.",
            choices: to_strings(SWITCH),
            default_display: "on",
            when: ApplyWhen::Now,
            when_detail: None,
            env_var: Some("LARP_DS_POLICE_RADIO"),
            idle: false,
            dualsense: true,
            no_reader: false,
            requires: &[],
            warning: None,
        },
    ];

    // ── [untested] Engine Quality, RT, Shadows, Streaming & LOD (80 keys) ───
    let untested_specs: &[UntestedSpec] = &[
        UntestedSpec { key: "desired_fps", group: "engine_streaming", label: "Desired frame rate", about: "A frame rate the title keeps beside the cap; no reader of it was found.", choices: &["30", "40", "60"], when: ApplyWhen::Now, when_detail: None, no_reader: true, warning: None },
        UntestedSpec { key: "directional_shadow_quality", group: "engine_shadows", label: "Sun shadow quality", about: "Quality of the sun's shadows.", choices: QUALITY, when: ApplyWhen::Reset, when_detail: Some("renderer reset"), no_reader: false, warning: None },
        UntestedSpec { key: "global_illumination_quality", group: "engine_rt", label: "Global illumination quality", about: "Quality of ray-traced global illumination.", choices: QUALITY, when: ApplyWhen::Reset, when_detail: Some("renderer reset"), no_reader: false, warning: None },
        UntestedSpec { key: "graphics_quality_preset", group: "engine_streaming", label: "Graphics quality preset", about: "The title's graphics preset number; no reader of it was found.", choices: &["0", "1", "2", "3"], when: ApplyWhen::Now, when_detail: None, no_reader: true, warning: None },
        UntestedSpec { key: "lighting_quality", group: "engine_quality", label: "Lighting quality", about: "Quality of the lighting.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "local_shadow_quality", group: "engine_shadows", label: "Local shadow quality", about: "Quality of the shadows of local lights.", choices: QUALITY, when: ApplyWhen::Reset, when_detail: Some("renderer reset"), no_reader: false, warning: None },
        UntestedSpec { key: "mirror_quality", group: "engine_rt", label: "Mirror quality", about: "Quality of mirror reflections.", choices: QUALITY, when: ApplyWhen::Reset, when_detail: Some("renderer reset"), no_reader: false, warning: None },
        UntestedSpec { key: "particle_quality", group: "engine_quality", label: "Particle quality", about: "Quality of particles.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "reflection_quality", group: "engine_rt", label: "Reflection quality", about: "Quality of reflections. Takes effect at next start (crash reported when changed live during play).", choices: QUALITY, when: ApplyWhen::Start, when_detail: Some("a crash was reported after changing reflections during play"), no_reader: false, warning: Some("Restart required — changing reflection quality live in-game has caused crashes.") },
        UntestedSpec { key: "subsurface_scatter_quality", group: "engine_quality", label: "Subsurface scattering", about: "Quality of subsurface scattering (skin and similar materials).", choices: QUALITY, when: ApplyWhen::Reset, when_detail: Some("renderer reset"), no_reader: false, warning: None },
        UntestedSpec { key: "tessellation", group: "engine_quality", label: "Tessellation", about: "Tessellation level.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "texture_quality", group: "engine_streaming", label: "Texture quality", about: "Texture quality; no reader of it was found.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: true, warning: None },
        UntestedSpec { key: "volumetrics_quality", group: "engine_quality", label: "Volumetrics quality", about: "Quality of volumetric effects (fog, light shafts).", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "water_quality", group: "engine_quality", label: "Water quality", about: "Quality of water.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "async_compute_enabled", group: "engine_streaming", label: "Asynchronous compute", about: "Lets the title run work on its asynchronous compute queue.", choices: SWITCH, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "alpha_transmission", group: "engine_quality", label: "Light through thin surfaces", about: "Quality of light through thin surfaces (leaves, cloth).", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "bvh_quality", group: "engine_rt", label: "Ray-tracing structure quality", about: "Quality of RT BVH structures. ultra+ (level 4) unlocks extended LOD distances with a 1,400 MiB RT arena.", choices: BVH_QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: Some("ultra+ doubles the RT BVH arena to 1,400 MiB (recommended for 16+ GB GPUs).") },
        UntestedSpec { key: "damage_models_enabled", group: "engine_quality", label: "Damage models", about: "Damage models of vehicles and objects.", choices: SWITCH, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "decal_quality", group: "engine_quality", label: "Decal quality", about: "Quality of decals.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "decoration_resolution_shift", group: "engine_streaming", label: "Decoration texture shift", about: "Resolution of decoration textures as a power-of-two shift down.", choices: &["0", "1", "2", "3"], when: ApplyWhen::Reset, when_detail: Some("renderer reset"), no_reader: false, warning: None },
        UntestedSpec { key: "deepsurface_quality", group: "engine_quality", label: "Deep surface quality", about: "Quality of deformable surfaces (snow, mud, sand).", choices: QUALITY, when: ApplyWhen::Reset, when_detail: Some("renderer reset"), no_reader: false, warning: None },
        UntestedSpec { key: "directional_screen_space_shadow_quality", group: "engine_shadows", label: "Sun screen-space shadows", about: "Quality of the sun's screen-space shadows.", choices: &["0", "1", "2", "3"], when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "fur_display_quality", group: "engine_quality", label: "Fur display quality", about: "Quality of fur.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "grass_lod", group: "engine_lod", label: "Grass detail distance", about: "Distance scale of grass detail.", choices: LOD_STD, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "hair_gpu_memory_budget", group: "engine_quality", label: "Hair memory budget", about: "Memory budget of hair on the GPU.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "hair_simulation_quality", group: "engine_quality", label: "Hair simulation quality", about: "Quality of hair simulation.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "lod_scale", group: "engine_lod", label: "Object detail distance", about: "Distance scale of object detail.", choices: LOD_STD, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "tex_lod_scale_global", group: "engine_lod", label: "Texture distance, all", about: "Texture detail distance scale across all textures.", choices: LOD_STD, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "tex_lod_scale_mat_high", group: "engine_lod", label: "Texture distance, high mat.", about: "Texture detail distance scale for high-detail materials.", choices: LOD_MAT_HIGH, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "tex_lod_scale_mat_med", group: "engine_lod", label: "Texture distance, medium mat.", about: "Texture detail distance scale for medium-detail materials.", choices: LOD_MAT_MED, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "tex_lod_scale_mat_low", group: "engine_lod", label: "Texture distance, low mat.", about: "Texture detail distance scale for low-detail materials.", choices: LOD_STD, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "tex_lod_scale_buildings", group: "engine_lod", label: "Texture distance, buildings", about: "Texture detail distance scale for buildings.", choices: LOD_STD, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "tex_lod_scale_objects", group: "engine_lod", label: "Texture distance, objects", about: "Texture detail distance scale for objects.", choices: LOD_STD, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "tex_lod_scale_hd", group: "engine_lod", label: "Texture distance, HD models", about: "Texture detail distance scale for high-detail models.", choices: LOD_STD, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "tex_lod_scale_orphan_hd", group: "engine_lod", label: "Texture distance, lone HD", about: "Texture detail distance scale for unparented high-detail models.", choices: LOD_STD, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "tex_lod_scale_lod", group: "engine_lod", label: "Texture distance, distant", about: "Texture detail distance scale for distant models.", choices: LOD_DISTANT, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "tex_lod_scale_slod1", group: "engine_lod", label: "Texture distance, far 1", about: "Texture detail distance scale for far models (SLOD 1).", choices: LOD_SLOD1, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "tex_lod_scale_slod2", group: "engine_lod", label: "Texture distance, far 2", about: "Texture detail distance scale for far models (SLOD 2).", choices: LOD_SLOD2, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "tex_lod_scale_slod3", group: "engine_lod", label: "Texture distance, far 3", about: "Texture detail distance scale for far models (SLOD 3).", choices: LOD_SLOD3, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "tex_lod_scale_slod4", group: "engine_lod", label: "Texture distance, far 4", about: "Texture detail distance scale for far models (SLOD 4).", choices: LOD_SLOD4, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "small_cull_threshold", group: "engine_lod", label: "Small object cull size", about: "Size below which small objects are culled.", choices: &["0", "0.5", "1", "2", "4"], when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "max_tex_upgrades_per_frame", group: "engine_streaming", label: "Texture upgrades a frame", about: "Maximum texture mip upgrades the streamer performs per frame.", choices: &["1", "2", "5", "10", "20", "40"], when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "texture_streaming_quality", group: "engine_streaming", label: "Texture streaming quality", about: "Quality of texture streaming.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "lens_flares_screen_res_div_exponent", group: "engine_quality", label: "Lens flare resolution shift", about: "Lens flare buffer resolution as power-of-two division of screen.", choices: &["0", "1", "2", "3", "4"], when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "ped_max_texture_quality", group: "engine_streaming", label: "People texture limit", about: "Highest texture quality of pedestrians.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "ped_prop_max_texture_quality", group: "engine_streaming", label: "People props texture limit", about: "Highest texture quality of pedestrian props.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "pom_quality", group: "engine_quality", label: "Parallax occlusion quality", about: "Quality of parallax occlusion mapping.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "rt_directional_shadows", group: "engine_rt", label: "Ray-traced sun shadows", about: "Quality of ray-traced sun shadows.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "rt_local_shadows", group: "engine_rt", label: "Ray-traced local shadows", about: "Quality of ray-traced shadows of local lights.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "rt_lod_light_shadows", group: "engine_rt", label: "Ray-traced distant lights", about: "Ray-traced shadows for distant LOD lights.", choices: SWITCH, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "rt_dynamic_shadows", group: "engine_rt", label: "Ray-traced moving shadows", about: "Ray-traced shadows of dynamic/moving objects.", choices: SWITCH, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "shadow_alpha_shadow_quality", group: "engine_shadows", label: "See-through shadow quality", about: "Quality of shadows cast by alpha/see-through surfaces.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "shadow_alpha_tinted_shadows", group: "engine_shadows", label: "Tinted see-through shadows", about: "Tinted shadows cast through translucent surfaces.", choices: SWITCH, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "shadow_grass_shadows", group: "engine_shadows", label: "Grass shadows", about: "Quality of grass shadows.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "shadow_long_shadows", group: "engine_shadows", label: "Long shadows", about: "Enables extended long shadows.", choices: SWITCH, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "shadow_particle_shadows", group: "engine_shadows", label: "Particle shadows", about: "Enables shadows cast by particles.", choices: SWITCH, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "sharpen_intensity", group: "engine_streaming", label: "Sharpening strength (adv.)", about: "Secondary engine sharpening strength; no reader of it was found.", choices: &["0", "0.25", "0.5", "0.75", "1", "1.25", "1.5", "2"], when: ApplyWhen::Now, when_detail: None, no_reader: true, warning: None },
        UntestedSpec { key: "ssro_sample_count", group: "engine_rt", label: "Screen-space samples", about: "Sample count for screen-space reflections and occlusion.", choices: &["1", "2", "4", "8"], when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "transfer_queues_enabled", group: "engine_streaming", label: "Transfer queues", about: "Lets the title use its D3D12 transfer queues.", choices: SWITCH, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "tree_quality", group: "engine_quality", label: "Tree quality", about: "Quality of trees and foliage.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "tree_tessellation_enabled", group: "engine_quality", label: "Tree tessellation", about: "Enables tessellation on trees.", choices: SWITCH, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "imposter_quality", group: "engine_quality", label: "Imposter quality", about: "Quality of distant object imposters.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "vehicle_lod_bias", group: "engine_lod", label: "Vehicle detail bias", about: "Detail distance bias for vehicles.", choices: &["-1", "-0.5", "0", "0.5", "1"], when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "vehicle_max_texture_quality", group: "engine_streaming", label: "Vehicle texture limit", about: "Highest texture quality of vehicles.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "vehicle_hd_count", group: "engine_quality", label: "High-detail vehicles", about: "Number of vehicles held in high detail simultaneously.", choices: &["0", "1", "2", "3", "4", "6", "8"], when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "volumetrics_lighting_quality", group: "engine_quality", label: "Volumetric lighting quality", about: "Quality of volumetric lighting.", choices: QUALITY, when: ApplyWhen::Reset, when_detail: Some("renderer reset"), no_reader: false, warning: None },
        UntestedSpec { key: "volumetrics_raymarch_resolution_unclamped", group: "engine_quality", label: "Volumetric full resolution", about: "Ray marching of volumetric effects at unclamped resolution.", choices: SWITCH, when: ApplyWhen::Reset, when_detail: Some("renderer reset"), no_reader: false, warning: None },
        UntestedSpec { key: "water_lighting_quality", group: "engine_quality", label: "Water lighting quality", about: "Quality of water lighting.", choices: QUALITY, when: ApplyWhen::Reset, when_detail: Some("renderer reset"), no_reader: false, warning: None },
        UntestedSpec { key: "water_reflection_res_x", group: "engine_quality", label: "Water reflection width", about: "Horizontal resolution of planar water reflections.", choices: &["256", "512", "1024", "2048"], when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "water_reflection_res_y", group: "engine_quality", label: "Water reflection height", about: "Vertical resolution of planar water reflections.", choices: &["128", "256", "512", "1024"], when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "water_reflection_ssr", group: "engine_quality", label: "Water screen-space reflection", about: "Screen-space reflections on water.", choices: SWITCH, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "water_simulation_quality", group: "engine_quality", label: "Water simulation quality", about: "Quality of water simulation.", choices: QUALITY, when: ApplyWhen::Reset, when_detail: Some("renderer reset"), no_reader: false, warning: None },
        UntestedSpec { key: "water_surface_wave_sim_quality", group: "engine_quality", label: "Water wave simulation", about: "Quality of water surface wave simulation.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "water_tessellation_quality", group: "engine_quality", label: "Water tessellation", about: "Tessellation quality of water.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "weapon_max_texture_quality", group: "engine_streaming", label: "Weapon texture limit", about: "Highest texture quality of weapons.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "world_height_shadow_quality", group: "engine_shadows", label: "Height-map shadow quality", about: "Quality of world height-map shadows.", choices: &["0", "1", "2", "3"], when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "map_msaa", group: "engine_quality", label: "Map multisampling", about: "Multisampling of the pause map.", choices: SWITCH, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "vrs_enabled", group: "engine_streaming", label: "Variable-rate shading", about: "Enables Direct3D 12 variable-rate shading.", choices: SWITCH, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "timecycle_quality", group: "engine_quality", label: "Time-of-day quality", about: "Quality of timecycle / time-of-day effects.", choices: QUALITY, when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
        UntestedSpec { key: "manual_mip_bias", group: "engine_streaming", label: "Texture level bias", about: "Manual texture mip LOD bias (below 0 sharper, above 0 blurrier).", choices: &["-2", "-1", "-0.5", "0", "0.5", "1"], when: ApplyWhen::Now, when_detail: None, no_reader: false, warning: None },
    ];

    for u in untested_specs {
        list.push(SettingMeta {
            key: u.key,
            page: SettingPage::Untested,
            section: "untested",
            group: u.group,
            label: u.label,
            about: u.about,
            choices: to_strings(u.choices),
            default_display: "engine",
            when: u.when,
            when_detail: u.when_detail,
            env_var: None,
            idle: false,
            dualsense: false,
            no_reader: u.no_reader,
            requires: &[],
            warning: u.warning,
        });
    }

    list
}

/// Curated advanced launch environment variables surfaced in Graphics Studio's Advanced Env tab.
pub fn build_advanced_env_schema() -> Vec<AdvancedEnvMeta> {
    vec![
        AdvancedEnvMeta { var: "LARP_TILE_HEAP_MB", group: "Memory & Streaming", label: "Stream TileHeap Budget (MiB)", about: "Overrides streaming texture pool budget (PLAY.cmd sets 12288; stock Series X = 6236, Series S = 3977).", baseline: "12288", kind: "select", choices: &["", "4096", "6236", "8192", "12288", "16384", "20480"] },
        AdvancedEnvMeta { var: "LARP_DSTORAGE_CACHE_GB", group: "Memory & Streaming", label: "DirectStorage Cache Cap (GB)", about: "Max unpacked texture cache in cache\\dstorage (0 disables cache; PLAY.cmd sets 200).", baseline: "200", kind: "select", choices: &["", "0", "20", "50", "100", "200"] },
        AdvancedEnvMeta { var: "LARP_STREAM_POOL_SCALE", group: "Memory & Streaming", label: "Streaming Metadata Pool Scale", about: "Explicit scale factor (1–16) for Path B coupled streaming metadata pools.", baseline: "auto", kind: "select", choices: &["", "1", "2", "4", "8", "16"] },
        AdvancedEnvMeta { var: "LARP_RT_ROOM", group: "Memory & Streaming", label: "RT Structure Arena Room", about: "1 gives every card Ultra RT room; 0 keeps stock sizing for Medium/High.", baseline: "auto (>=9 GB)", kind: "select", choices: &["", "0", "1"] },
        AdvancedEnvMeta { var: "LARP_CORES", group: "CPU & Threads", label: "CPU Thread Placement", about: "fast pins title threads to preferred L3 CCD0; primary uses primary cores; free disables affinity.", baseline: "fast", kind: "select", choices: &["", "fast", "primary", "free"] },
        AdvancedEnvMeta { var: "LARP_BG_CCD", group: "CPU & Threads", label: "Secondary CCD Background Offload", about: "Offloads I/O, PSO, Fidelity, and maintenance workers to CCD1 on dual-CCD CPUs.", baseline: "1", kind: "select", choices: &["", "1", "0"] },
        AdvancedEnvMeta { var: "LARP_AUDIO_CORES", group: "CPU & Threads", label: "Audio Worker Affinity", about: "Where hustler-sound decode threads are pinned.", baseline: "auto", kind: "select", choices: &["", "auto", "fast", "primary", "background", "all"] },
        AdvancedEnvMeta { var: "LARP_READ_THREADS", group: "CPU & Threads", label: "File Reader Threads", about: "Overrides automatic pc-reads-* worker count (1–32).", baseline: "auto", kind: "select", choices: &["", "4", "8", "12", "16", "24"] },
        AdvancedEnvMeta { var: "LARP_LARGE_PAGES", group: "CPU & Threads", label: "2 MiB Large OS Pages", about: "Uses 2 MiB large pages when SeLockMemoryPrivilege is available.", baseline: "1", kind: "select", choices: &["", "1", "0"] },
        AdvancedEnvMeta { var: "LARP_ULTRAWIDE", group: "Display & Overlays", label: "Ultrawide Screen Auto-Patch", about: "1 patches the engine to your screen's native ultrawide resolution even when resolution = default.", baseline: "0", kind: "select", choices: &["", "0", "1"] },
        AdvancedEnvMeta { var: "LARP_NO_LETTERBOX", group: "Display & Overlays", label: "Cutscene Letterbox Removal", about: "Auto removes black bars on wide (>16:9) outputs; 1 always removes; 0 always keeps.", baseline: "auto", kind: "select", choices: &["", "1", "0"] },
        AdvancedEnvMeta { var: "LARP_HDR_AUTO", group: "Display & Overlays", label: "Auto-Enable HDR10", about: "1 opts into HDR10 automatically when Windows HDR is active.", baseline: "0", kind: "select", choices: &["", "0", "1"] },
        AdvancedEnvMeta { var: "LARP_RENODX", group: "Display & Overlays", label: "Native RenoDX HDR Grading", about: "1 enables RenoDRT grading shaders in HDR10; 0 bypasses Tier 2 shader grading.", baseline: "1", kind: "select", choices: &["", "1", "0"] },
        AdvancedEnvMeta { var: "LARP_PERF_OVERLAY", group: "Display & Overlays", label: "Start With F9 Perf Overlay", about: "Starts the game with the F9 performance panel already visible.", baseline: "off", kind: "select", choices: &["", "off", "mini", "full"] },
        AdvancedEnvMeta { var: "LARP_NATIVE_PC_CONFIG", group: "Display & Overlays", label: "Pause-Menu PC Config Screen", about: "1 injects Hustler's native PC Config tabs into the in-game pause menu.", baseline: "0", kind: "select", choices: &["", "0", "1"] },
        AdvancedEnvMeta { var: "LARP_AF16", group: "Graphics & NGX", label: "Force 16x Anisotropic Filtering", about: "Upgrades multi-mip color samplers to 16x AF unless set to 0.", baseline: "1", kind: "select", choices: &["", "1", "0"] },
        AdvancedEnvMeta { var: "LARP_SMOOTH_LAMP_SHADOWS", group: "Graphics & NGX", label: "49-Tap Smooth RT Lamp Shadows", about: "Opt-in 49-tap RT lamp shadow denoiser (PLAY.cmd sets 1).", baseline: "1", kind: "select", choices: &["", "1", "0"] },
        AdvancedEnvMeta { var: "LARP_FRAME_WARP_WITH_FG", group: "Graphics & NGX", label: "Reflex 2 Frame Warp + DLSS FG Coexistence", about: "1 allows Frame Warp alongside DLSS Frame Gen via distortion field (default 0 pauses Warp cleanly).", baseline: "0", kind: "select", choices: &["", "0", "1"] },
        AdvancedEnvMeta { var: "LARP_FRAME_WARP_FG_FIELD", group: "Graphics & NGX", label: "Frame Warp Distortion Field Tag", about: "Tags bidirectional distortion field for Streamline when LARP_FRAME_WARP_WITH_FG=1.", baseline: "1", kind: "select", choices: &["", "1", "0"] },
        AdvancedEnvMeta { var: "LARP_NR_PASSES", group: "Graphics & NGX", label: "DLSS 5 Neural Rendering Passes", about: "Chained NGX Feature 18 passes (1–3).", baseline: "1", kind: "select", choices: &["", "1", "2", "3"] },
        AdvancedEnvMeta { var: "LARP_NR_BLEND", group: "Graphics & NGX", label: "DLSS 5 Neural Rendering Blend", about: "Linear blend strength for Neural Rendering output (0.0–1.0).", baseline: "1.0", kind: "select", choices: &["", "0.25", "0.5", "0.75", "1.0"] },
        AdvancedEnvMeta { var: "LARP_NR_STYLE", group: "Graphics & NGX", label: "DLSS 5 Neural Rendering Style", about: "Neural Rendering look preset.", baseline: "natural", kind: "select", choices: &["", "standard", "natural", "cinematic"] },
        AdvancedEnvMeta { var: "LARP_SL_UI", group: "Graphics & NGX", label: "Streamline UI Recomposition", about: "Controls alpha-preserving UI plane tagging for DLSS-G.", baseline: "1", kind: "select", choices: &["", "1", "0"] },
        AdvancedEnvMeta { var: "LARP_PC_RENDER_PREPARE", group: "Graphics & NGX", label: "Pre-Play PSO Compilation Check", about: "0 skips pre-play pipeline cache compilation check at startup.", baseline: "1", kind: "select", choices: &["", "1", "0"] },
    ]
}

/// Normalizes a setting value read from `settings.ini` or submitted by the UI.
/// Handles:
/// - `default` (and `auto` for `resolution`)
/// - Legacy `shadow_soft_shadows` strings (`low`->`0%`, `medium`->`35%`, `high`/`ultra`->`100%`)
/// - Case-insensitive matching against canonical `SettingMeta.choices`.
pub fn normalize_setting_value(meta: &SettingMeta, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("default") {
        return Some("default".to_string());
    }
    if meta.key == "resolution" && trimmed.eq_ignore_ascii_case("auto") {
        return Some("default".to_string());
    }
    if meta.key == "resolution" {
        if let Some((w, h)) = parse_resolution_wxh(trimmed) {
            if is_supported_custom_resolution(w, h) {
                return Some(format!("{w}x{h}"));
            }
            return None;
        }
    }
    if meta.key == "hud_scale" {
        if let Ok(v) = trimmed.parse::<f64>() {
            if (0.80..=2.00).contains(&v) {
                return Some(format!("{v:.2}"));
            }
            return None;
        }
    }
    if meta.key == "fov_scale" {
        if let Ok(v) = trimmed.parse::<f64>() {
            if (0.50..=2.00).contains(&v) {
                return Some(format!("{v:.2}"));
            }
            return None;
        }
    }
    if meta.key == "safezone_min_x" || meta.key == "safezone_min_y" {
        if let Ok(v) = trimmed.parse::<f64>() {
            if (0.10..=0.93).contains(&v) {
                return Some(format!("{v:.2}"));
            }
            return None;
        }
    }
    if meta.key == "shadow_soft_shadows" {
        match trimmed.to_ascii_lowercase().as_str() {
            "low" => return Some("0%".to_string()),
            "medium" => return Some("35%".to_string()),
            "high" | "ultra" => return Some("100%".to_string()),
            _ => {}
        }
    }
    if let Some(found) = meta
        .choices
        .iter()
        .find(|c| c.eq_ignore_ascii_case(trimmed))
    {
        return Some(found.clone());
    }
    // Numeric equivalence fallback (e.g., "1.0" -> "1", "100" -> "100%" for % choices)
    if let Ok(num) = trimmed.trim_end_matches('%').trim().parse::<f64>() {
        for c in &meta.choices {
            if let Ok(cn) = c.trim_end_matches('%').trim().parse::<f64>() {
                if (cn - num).abs() < 1e-4 {
                    return Some(c.clone());
                }
            }
        }
    }
    None
}

pub fn find_setting<'a>(schema: &'a [SettingMeta], key: &str) -> Option<&'a SettingMeta> {
    schema.iter().find(|s| s.key.eq_ignore_ascii_case(key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn schema_has_exact_138_unique_keys_matching_hustler_source() {
        let schema = build_settings_schema();
        assert_eq!(schema.len(), 138, "Must match exact 138 keys in larp-game/src/settings.rs");

        let mut seen = HashSet::new();
        for s in &schema {
            assert!(seen.insert(s.key), "Duplicate setting key: {}", s.key);
        }

        let picture_count = schema.iter().filter(|s| s.page == SettingPage::Picture).count();
        let untested_count = schema.iter().filter(|s| s.page == SettingPage::Untested).count();
        let idle_count = schema.iter().filter(|s| s.idle).count();
        let dualsense_count = schema.iter().filter(|s| s.dualsense).count();
        let graphics_studio_count = schema.iter().filter(|s| !s.idle && !s.dualsense).count();

        assert_eq!(picture_count, 58);
        assert_eq!(untested_count, 80);
        assert_eq!(idle_count, 3);
        assert_eq!(dualsense_count, 4);
        assert_eq!(graphics_studio_count, 131);

        // Verify first_person_fov is 60..120 (61 choices)
        let fov = find_setting(&schema, "first_person_fov").unwrap();
        assert_eq!(fov.choices.first().map(String::as_str), Some("60"));
        assert_eq!(fov.choices.last().map(String::as_str), Some("120"));
        assert_eq!(fov.choices.len(), 61);

        // Verify custom WxH resolution validation & normalization
        let res = find_setting(&schema, "resolution").unwrap();
        assert_eq!(normalize_setting_value(res, "3440X1440").as_deref(), Some("3440x1440"));
        assert_eq!(normalize_setting_value(res, "3840x1200").as_deref(), Some("3840x1200"));
        assert_eq!(normalize_setting_value(res, "7680x2160"), None);
        assert_eq!(normalize_setting_value(res, "320x200"), None);

        // Verify aspect classification (16:10 must NOT be mislabeled as ultrawide!)
        assert_eq!(classify_aspect(2560, 1440), AspectCategory::Standard16x9);
        assert_eq!(classify_aspect(2560, 1600), AspectCategory::Tall16x10);
        assert!(!classify_aspect(2560, 1600).is_ultrawide());
        assert_eq!(classify_aspect(3440, 1440), AspectCategory::Ultrawide21x9);
        assert!(classify_aspect(3440, 1440).is_ultrawide());
        assert_eq!(classify_aspect(5120, 1440), AspectCategory::SuperUltrawide32x9);

        // Verify HUD scale, FOV scale, safezone floor & loading art normalization
        let hs = find_setting(&schema, "hud_scale").unwrap();
        assert_eq!(normalize_setting_value(hs, "0.85").as_deref(), Some("0.85"));
        assert_eq!(normalize_setting_value(hs, "1.12").as_deref(), Some("1.12"));
        assert_eq!(normalize_setting_value(hs, "0.70"), None);
        assert_eq!(normalize_setting_value(hs, "2.50"), None);

        let fs = find_setting(&schema, "fov_scale").unwrap();
        assert_eq!(normalize_setting_value(fs, "1.15").as_deref(), Some("1.15"));
        assert_eq!(normalize_setting_value(fs, "0.40"), None);

        let szx = find_setting(&schema, "safezone_min_x").unwrap();
        assert_eq!(normalize_setting_value(szx, "0.5").as_deref(), Some("0.50"));
        assert_eq!(normalize_setting_value(szx, "0.75").as_deref(), Some("0.75"));
        assert_eq!(normalize_setting_value(szx, "0.95"), None);
        assert_eq!(detect_safezone_preset_id("0.50", "0.93"), "uw32");
        assert_eq!(detect_safezone_preset_id("0.75", "default"), "uw21");
        assert_eq!(detect_safezone_preset_id("default", "default"), "edge");
        assert_eq!(detect_safezone_preset_id("0.62", "0.80"), "custom");

        let la = find_setting(&schema, "loading_art").unwrap();
        assert_eq!(normalize_setting_value(la, "fill").as_deref(), Some("fill"));
        assert_eq!(normalize_setting_value(la, "fit").as_deref(), Some("fit"));

        // Verify legacy shadow_soft_shadows normalization
        let soft = find_setting(&schema, "shadow_soft_shadows").unwrap();
        assert_eq!(normalize_setting_value(soft, "ultra").as_deref(), Some("100%"));
        assert_eq!(normalize_setting_value(soft, "high").as_deref(), Some("100%"));
        assert_eq!(normalize_setting_value(soft, "medium").as_deref(), Some("35%"));
        assert_eq!(normalize_setting_value(soft, "low").as_deref(), Some("0%"));
    }
}
