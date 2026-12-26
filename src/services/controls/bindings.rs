use crate::core::backup;
use crate::core::config_io::{WriteOutcome, WritePolicy, atomic_write_bytes, patch_ini_file};
use crate::core::ini_patch::{Eol, IniOp, IniPatchMode, parse_ini};
use crate::core::paths::LauncherPaths;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::controls::vk_map;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Exact verified `DEFAULT_BINDINGS_INI` from `source/crates/hustler-input/src/mnk.rs:365-420`.
pub const DEFAULT_BINDINGS_INI: &str = "\
# Save to reload bindings while playing, or use F10 -> Controls.\r\n\
# Restart to change Enabled, NativeAim, MenuMouse or prompt icons.\r\n\
# Live hotkeys: F5 = on-foot mode, F6 = cursor lock, F8 = auto-center, [/] = AimSensitivity\r\n\
Sensitivity = 0.135\r\n\
NativeAim = 1\r\n\
AimSensitivity = 0.0015\r\n\
InvertY = 0\r\n\
MenuMouse = 1\r\n\
Prompts = auto\r\n\
# Set to 0 when your on-foot bindings already match the game controller layout.\r\n\
AutoPadLayout = 1\r\n\
KeyboardDriving = 1\r\n\
VehicleAutoCenter = auto\r\n\
NativeActions = 1\r\n\
WheelWeaponSwitch = 1\r\n\
Headlights = H\r\n\
QuickThrow = G\r\n\
SwitchShoulder = X\r\n\
Dive = Ctrl\r\n\
VehicleAim = Mouse2\r\n\
Nitro = none\r\n\
Horn = N\r\n\
Handbrake = Space\r\n\
AircraftYawLeft = Q\r\n\
AircraftYawRight = E\r\n\
AircraftPitchForward = Shift\r\n\
AircraftPitchBack = Ctrl\r\n\
AircraftGear = G\r\n\
Focus = CapsLock, Mouse4\r\n\
RightStickMouse = Alt\r\n\
MoveUp = W\r\n\
MoveDown = S\r\n\
MoveLeft = A\r\n\
MoveRight = D\r\n\
Sprint = none\r\n\
SprintMode = tap\r\n\
RT = Mouse1\r\n\
LT = Mouse2\r\n\
A = Shift, Enter\r\n\
B = R, Backspace\r\n\
X = Space, X\r\n\
Y = F\r\n\
LB = Tab\r\n\
RB = Q, Mouse5\r\n\
LS = Ctrl\r\n\
RS = C, Mouse3\r\n\
Menu = Esc\r\n\
View = V\r\n\
DpadUp = Up\r\n\
DpadDown = Down\r\n\
DpadLeft = Left\r\n\
DpadRight = E, Right\r\n\
LookUp = I\r\n\
LookDown = K\r\n\
LookLeft = J\r\n\
LookRight = L\r\n";

/// Restart-only keys in `bindings.ini` (`mnk.rs:367, 862`).
pub const RESTART_ONLY_KEYS: &[&str] = &["Enabled", "NativeAim", "MenuMouse", "Prompts"];

#[derive(Debug, Clone, Copy, Serialize)]
pub struct BindingsOptionMeta {
    pub key: &'static str,
    pub aliases: &'static [&'static str],
    pub label: &'static str,
    pub about: &'static str,
    pub kind: &'static str, // "bool" | "float" | "int" | "enum"
    pub default_value: &'static str,
    pub choices: &'static [&'static str],
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub restart_required: bool,
}

pub const BINDINGS_OPTIONS: &[BindingsOptionMeta] = &[
    BindingsOptionMeta { key: "Enabled", aliases: &[], label: "Built-In KBM Enabled", about: "Enables Hustler built-in keyboard & mouse (must be 0 while TrueKeys is active).", kind: "bool", default_value: "1", choices: &["0", "1"], min: None, max: None, restart_required: true },
    BindingsOptionMeta { key: "NativeAim", aliases: &[], label: "Native 1:1 Mouse Aim", about: "Feeds raw mouse look straight into the game camera instead of virtual right stick.", kind: "bool", default_value: "1", choices: &["0", "1"], min: None, max: None, restart_required: true },
    BindingsOptionMeta { key: "AimSensitivity", aliases: &["MouseSensitivity"], label: "Aim Sensitivity (rad/count)", about: "1:1 camera mouse sensitivity (radians per count; [ and ] adjust live).", kind: "float", default_value: "0.0015", choices: &[], min: Some(0.00005), max: Some(0.05), restart_required: false },
    BindingsOptionMeta { key: "Sensitivity", aliases: &[], label: "Virtual Stick Sensitivity", about: "Mouse speed when acting as virtual right stick (weapon wheel, lockpicking, RightStickMouse).", kind: "float", default_value: "0.135", choices: &[], min: Some(0.02), max: Some(0.50), restart_required: false },
    BindingsOptionMeta { key: "InvertY", aliases: &[], label: "Invert Mouse Y", about: "Inverts vertical camera look direction.", kind: "bool", default_value: "0", choices: &["0", "1"], min: None, max: None, restart_required: false },
    BindingsOptionMeta { key: "MenuMouse", aliases: &[], label: "Mouse in Menus & Map", about: "Enables cursor navigation and clicking in pause menus and world map.", kind: "bool", default_value: "1", choices: &["0", "1"], min: None, max: None, restart_required: true },
    BindingsOptionMeta { key: "Prompts", aliases: &[], label: "Button Prompt Icons", about: "Icon style shown on screen: auto (follows last device), keys, xbox, or playstation.", kind: "enum", default_value: "auto", choices: &["auto", "keys", "xbox", "playstation"], min: None, max: None, restart_required: true },
    BindingsOptionMeta { key: "AutoPadLayout", aliases: &["auto_pad_layout"], label: "Auto-Follow In-Game Pad Layout", about: "Routes keys through the game's active controller layout preset.", kind: "bool", default_value: "1", choices: &["0", "1"], min: None, max: None, restart_required: false },
    BindingsOptionMeta { key: "KeyboardDriving", aliases: &["keyboard_driving"], label: "Keyboard Driving Overrides", about: "W/S for gas/brake, Shift/Ctrl lean, Space handbrake (F5 toggles live).", kind: "bool", default_value: "1", choices: &["0", "1"], min: None, max: None, restart_required: false },
    BindingsOptionMeta { key: "GasRiseMs", aliases: &["gas_rise_ms"], label: "Gas Ramp Rise (ms)", about: "Smoothly ramps keyboard throttle from 0 to 100% over this duration (0 = instant).", kind: "int", default_value: "0", choices: &[], min: Some(0.0), max: Some(5000.0), restart_required: false },
    BindingsOptionMeta { key: "GasFallMs", aliases: &["gas_fall_ms"], label: "Gas Ramp Fall (ms)", about: "Throttle release ramp duration when GasRiseMs > 0.", kind: "int", default_value: "250", choices: &[], min: Some(0.0), max: Some(5000.0), restart_required: false },
    BindingsOptionMeta { key: "VehicleAutoCenter", aliases: &["vehicle_auto_center"], label: "Vehicle Camera Auto-Center", about: "Whether the camera centers behind the vehicle: off, auto (after 1.5s), or on (F8 cycles).", kind: "enum", default_value: "auto", choices: &["off", "auto", "on"], min: None, max: None, restart_required: false },
    BindingsOptionMeta { key: "NativeActions", aliases: &["native_actions"], label: "Native PC Actions Bridge", about: "Enables dedicated keys for headlights, quick throw, shoulder swap, dive, vehicle aim, nitro.", kind: "bool", default_value: "1", choices: &["0", "1"], min: None, max: None, restart_required: false },
    BindingsOptionMeta { key: "WheelWeaponSwitch", aliases: &["wheel_weapon_switch"], label: "Scroll-Wheel Weapon Switch", about: "Mouse wheel cycles weapons on foot and scrolls items in weapon wheel.", kind: "bool", default_value: "1", choices: &["0", "1"], min: None, max: None, restart_required: false },
    BindingsOptionMeta { key: "SprintMode", aliases: &[], label: "Auto-Sprint Behavior", about: "Behavior of optional Sprint key while moving: tap (Tap A), holda (Hold A), click (LS click), hold (Hold LS).", kind: "enum", default_value: "tap", choices: &["tap", "holda", "click", "hold"], min: None, max: None, restart_required: false },
];

#[derive(Debug, Clone, Copy, Serialize)]
pub struct BindingsSlotMeta {
    pub key: &'static str,
    pub aliases: &'static [&'static str],
    pub label: &'static str,
    pub category: &'static str,
    pub about: &'static str,
    pub default_text: &'static str,
    pub multi_key: bool,
}

/// All 40 control slots from `source/crates/hustler-input/src/mnk.rs:319-360`.
pub const BINDINGS_SLOTS: &[BindingsSlotMeta] = &[
    // Movement & On-Foot (multi-key)
    BindingsSlotMeta { key: "MoveUp", aliases: &[], label: "Move / Gas (LS Up)", category: "on_foot", about: "Move forward on foot, accelerate in vehicles when KeyboardDriving=1.", default_text: "W", multi_key: true },
    BindingsSlotMeta { key: "MoveDown", aliases: &[], label: "Back / Brake (LS Down)", category: "on_foot", about: "Move backward on foot, brake/reverse in vehicles when KeyboardDriving=1.", default_text: "S", multi_key: true },
    BindingsSlotMeta { key: "MoveLeft", aliases: &[], label: "Strafe / Steer Left", category: "on_foot", about: "Left stick left.", default_text: "A", multi_key: true },
    BindingsSlotMeta { key: "MoveRight", aliases: &[], label: "Strafe / Steer Right", category: "on_foot", about: "Left stick right.", default_text: "D", multi_key: true },
    BindingsSlotMeta { key: "Sprint", aliases: &[], label: "Auto-Sprint (Optional)", category: "on_foot", about: "Optional dedicated sprint key while moving (uses SprintMode).", default_text: "none", multi_key: true },
    BindingsSlotMeta { key: "RT", aliases: &[], label: "Shoot / Right Trigger", category: "combat", about: "Right trigger (shoot / fire).", default_text: "Mouse1", multi_key: true },
    BindingsSlotMeta { key: "LT", aliases: &[], label: "Aim / Left Trigger", category: "combat", about: "Left trigger (aim).", default_text: "Mouse2", multi_key: true },
    BindingsSlotMeta { key: "A", aliases: &[], label: "Sprint / Confirm (A)", category: "gamepad", about: "Xbox A button: sprint/run, confirm in menus.", default_text: "Shift, Enter", multi_key: true },
    BindingsSlotMeta { key: "B", aliases: &[], label: "Reload / Cancel (B)", category: "gamepad", about: "Xbox B button (reload, cancel/back).", default_text: "R, Backspace", multi_key: true },
    BindingsSlotMeta { key: "X", aliases: &[], label: "Jump / Melee (X)", category: "gamepad", about: "Xbox X button (jump, climb, boat jump, Auto Drive).", default_text: "Space, X", multi_key: true },
    BindingsSlotMeta { key: "Y", aliases: &[], label: "Enter / Exit Vehicle (Y)", category: "gamepad", about: "Xbox Y button.", default_text: "F", multi_key: true },
    BindingsSlotMeta { key: "LB", aliases: &[], label: "Weapon Wheel / Loadout (LB)", category: "combat", about: "Xbox Left Bumper.", default_text: "Tab", multi_key: true },
    BindingsSlotMeta { key: "RB", aliases: &[], label: "Cover / Car Fire (RB)", category: "combat", about: "Xbox Right Bumper.", default_text: "Q, Mouse5", multi_key: true },
    BindingsSlotMeta { key: "LS", aliases: &[], label: "Crouch / Gear (LS)", category: "on_foot", about: "Crouch on foot. Driving uses Shift/Ctrl to lean.", default_text: "Ctrl", multi_key: true },
    BindingsSlotMeta { key: "RS", aliases: &[], label: "Look Behind (RS)", category: "on_foot", about: "Xbox Right Stick click.", default_text: "C, Mouse3", multi_key: true },
    BindingsSlotMeta { key: "Focus", aliases: &[], label: "Focus / Special (LS+RS)", category: "combat", about: "1-button LS + RS press simultaneously.", default_text: "CapsLock, Mouse4", multi_key: true },
    BindingsSlotMeta { key: "Menu", aliases: &[], label: "Pause / Menu (Start)", category: "menu", about: "Open pause menu.", default_text: "Esc", multi_key: true },
    BindingsSlotMeta { key: "View", aliases: &[], label: "Camera / Map (View)", category: "menu", about: "Cycle camera distance or open map.", default_text: "V", multi_key: true },
    BindingsSlotMeta { key: "DpadUp", aliases: &[], label: "D-Pad Up (Phone)", category: "menu", about: "D-Pad Up / Cellphone.", default_text: "Up", multi_key: true },
    BindingsSlotMeta { key: "DpadDown", aliases: &[], label: "D-Pad Down (Quick Nav)", category: "menu", about: "D-Pad Down / Quick Navigation.", default_text: "Down", multi_key: true },
    BindingsSlotMeta { key: "DpadLeft", aliases: &[], label: "D-Pad Left (Vehicle Menu)", category: "menu", about: "D-Pad Left / Vehicle Menu.", default_text: "Left", multi_key: true },
    BindingsSlotMeta { key: "DpadRight", aliases: &[], label: "D-Pad Right / Interact", category: "on_foot", about: "D-Pad Right / Context Interact / Partner Menu.", default_text: "E, Right", multi_key: true },

    // Vehicle & Aircraft
    BindingsSlotMeta { key: "Horn", aliases: &[], label: "Horn", category: "vehicle", about: "Sound the horn while driving.", default_text: "N", multi_key: false },
    BindingsSlotMeta { key: "Handbrake", aliases: &[], label: "Driving Handbrake (A)", category: "vehicle", about: "Land-vehicle handbrake when KeyboardDriving=1.", default_text: "Space", multi_key: false },
    BindingsSlotMeta { key: "AircraftYawLeft", aliases: &["aircraft_yaw_left", "YawLeft"], label: "Aircraft Yaw Left (X)", category: "aircraft", about: "Yaw left in aircraft when KeyboardDriving=1.", default_text: "Q", multi_key: false },
    BindingsSlotMeta { key: "AircraftYawRight", aliases: &["aircraft_yaw_right", "YawRight"], label: "Aircraft Yaw Right (B)", category: "aircraft", about: "Yaw right in aircraft when KeyboardDriving=1.", default_text: "E", multi_key: false },
    BindingsSlotMeta { key: "AircraftPitchForward", aliases: &[], label: "Aircraft Pitch Forward", category: "aircraft", about: "Lower the nose. Bind both pitch directions to use W/S for throttle.", default_text: "Shift", multi_key: true },
    BindingsSlotMeta { key: "AircraftPitchBack", aliases: &[], label: "Aircraft Pitch Back", category: "aircraft", about: "Raise the nose.", default_text: "Ctrl", multi_key: true },
    BindingsSlotMeta { key: "AircraftGear", aliases: &["aircraft_gear", "LandingGear"], label: "Aircraft Landing Gear (LS)", category: "aircraft", about: "Toggle landing gear while piloting.", default_text: "G", multi_key: false },

    // Native Actions (single-key)
    BindingsSlotMeta { key: "Headlights", aliases: &["headlights"], label: "Vehicle Headlights (Native)", category: "vehicle", about: "Native PC headlights toggle in cars without ducking.", default_text: "H", multi_key: false },
    BindingsSlotMeta { key: "QuickThrow", aliases: &["quick_throw"], label: "Quick Throw / Detonate", category: "combat", about: "Native PC quick-throw while aiming and detonate explosives.", default_text: "G", multi_key: false },
    BindingsSlotMeta { key: "SwitchShoulder", aliases: &["switch_shoulder"], label: "Switch Shoulder (Aiming)", category: "combat", about: "Native PC camera shoulder swap while aiming.", default_text: "X", multi_key: false },
    BindingsSlotMeta { key: "Dive", aliases: &["dive"], label: "Swim Dive (Native)", category: "on_foot", about: "Native PC underwater dive key while swimming.", default_text: "Ctrl", multi_key: false },
    BindingsSlotMeta { key: "VehicleAim", aliases: &["vehicle_aim"], label: "Vehicle Drive-By Aim", category: "vehicle", about: "Native PC car/boat drive-by aim without braking.", default_text: "Mouse2", multi_key: false },
    BindingsSlotMeta { key: "Nitro", aliases: &["nitro", "vehicle_boost", "boost"], label: "Vehicle Nitro / Boost (Native)", category: "vehicle", about: "Optional separate Nitro boost key in land vehicles.", default_text: "none", multi_key: false },

    // Right Stick / Minigame
    BindingsSlotMeta { key: "RightStickMouse", aliases: &["right_stick_mouse"], label: "Mouse -> Right Stick", category: "minigame", about: "Hold under NativeAim=1 to steer the 360-degree Right Stick with mouse.", default_text: "Alt", multi_key: false },
    BindingsSlotMeta { key: "LookUp", aliases: &[], label: "Right Stick Up (Minigame)", category: "minigame", about: "Keyboard Right Stick up fallback.", default_text: "I", multi_key: true },
    BindingsSlotMeta { key: "LookDown", aliases: &[], label: "Right Stick Down (Minigame)", category: "minigame", about: "Keyboard Right Stick down fallback.", default_text: "K", multi_key: true },
    BindingsSlotMeta { key: "LookLeft", aliases: &[], label: "Right Stick Left (Minigame)", category: "minigame", about: "Keyboard Right Stick left fallback.", default_text: "J", multi_key: true },
    BindingsSlotMeta { key: "LookRight", aliases: &[], label: "Right Stick Right (Minigame)", category: "minigame", about: "Keyboard Right Stick right fallback.", default_text: "L", multi_key: true },
];

#[derive(Debug, Clone, Serialize)]
pub struct KbmArbitrationState {
    /// `"truekeys" | "hustler" | "conflict_both" | "disabled" | "vise_mnk"`
    pub active_engine: String,
    pub truekeys_dll_active: bool,
    pub truekeys_dll_disabled: bool,
    pub truekeys_ini_exists: bool,
    pub truekeys_vodka_on: bool,
    pub bindings_ini_exists: bool,
    pub bindings_enabled: bool,
    pub vise_mnk_installed: bool,
    pub vise_mnk_status: String, // "standby" | "active_conflict" | "disabled" | "not_installed"
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BindingsState {
    pub exists: bool,
    pub path: String,
    pub enabled: bool,
    pub has_explicit_actions: bool,
    pub options: BTreeMap<String, String>,
    pub slots: BTreeMap<String, String>,
    pub options_meta: Vec<BindingsOptionMeta>,
    pub slots_meta: Vec<BindingsSlotMeta>,
}

pub fn read_bindings_state(paths: &LauncherPaths) -> BindingsState {
    let path = paths.bindings_ini();
    let exists = path.is_file();
    let parsed = if exists {
        std::fs::read(&path)
            .map(|b| parse_ini(&b))
            .unwrap_or_default()
    } else {
        Default::default()
    };

    let get_with_aliases = |key: &str, aliases: &[&str]| -> Option<String> {
        if let Some(v) = parsed.get_flat(key) {
            return Some(v.to_string());
        }
        for a in aliases {
            if let Some(v) = parsed.get_flat(a) {
                return Some(v.to_string());
            }
        }
        None
    };

    let enabled = get_with_aliases("Enabled", &[])
        .map(|v| parse_flag(&v).unwrap_or(true))
        .unwrap_or(true);

    let mut options = BTreeMap::new();
    for meta in BINDINGS_OPTIONS {
        let val = get_with_aliases(meta.key, meta.aliases)
            .unwrap_or_else(|| meta.default_value.to_string());
        options.insert(meta.key.to_string(), val);
    }

    let mut has_explicit_actions = false;
    let mut slots = BTreeMap::new();
    for meta in BINDINGS_SLOTS {
        if let Some(v) = get_with_aliases(meta.key, meta.aliases) {
            has_explicit_actions = true;
            slots.insert(meta.key.to_string(), v);
        } else {
            slots.insert(meta.key.to_string(), meta.default_text.to_string());
        }
    }

    BindingsState {
        exists,
        path: paths.rel_to_root(&path),
        enabled,
        has_explicit_actions,
        options,
        slots,
        options_meta: BINDINGS_OPTIONS.to_vec(),
        slots_meta: BINDINGS_SLOTS.to_vec(),
    }
}

pub fn compute_arbitration(paths: &LauncherPaths, truekeys_vodka_on: bool) -> KbmArbitrationState {
    let tk_active = paths.bin_mods_dir().join("truekeys.dll").is_file();
    let tk_disabled = paths
        .bin_mods_dir()
        .join(".disabled")
        .join("truekeys.dll")
        .is_file();
    let tk_ini = paths.bin_truekeys_ini().is_file();

    let bstate = read_bindings_state(paths);
    let bindings_enabled = bstate.exists && bstate.enabled;

    let vise_mnk_active = paths.bin_plugins_dir().join("vise-mnk.asi").is_file();
    let vise_mnk_disabled = paths
        .bin_plugins_dir()
        .join(".disabled")
        .join("vise-mnk.asi")
        .is_file();
    let vise_mnk_ini_path = paths.bin_plugins_dir().join("vise-mnk.ini");
    let vise_mnk_ini_enabled = std::fs::read(&vise_mnk_ini_path)
        .ok()
        .map(|b| parse_ini(&b))
        .and_then(|p| p.get_flat("enabled").and_then(parse_flag))
        .unwrap_or(false);

    let mut warnings = Vec::new();

    let vise_mnk_status = if !vise_mnk_active && !vise_mnk_disabled {
        "not_installed".to_string()
    } else if !vise_mnk_active {
        "disabled".to_string()
    } else if vise_mnk_ini_enabled && (tk_active || bindings_enabled) {
        warnings.push(
            "bin/plugins/vise-mnk.ini has enabled = 1 while another KBM engine is active — disable vise-mnk.ini to avoid double input."
                .to_string(),
        );
        "active_conflict".to_string()
    } else {
        "standby".to_string()
    };

    let active_engine = match (tk_active, bindings_enabled) {
        (true, true) => {
            warnings.push(
                "CRITICAL: Both TrueKeys (bin/mods/truekeys.dll) and Hustler Built-In KBM (bindings.ini Enabled = 1) are active! Disable one before launching."
                    .to_string(),
            );
            "conflict_both".to_string()
        }
        (true, false) => {
            if !tk_ini {
                warnings.push(
                    "bin/mods/truekeys.dll is enabled but bin/truekeys.ini is missing."
                        .to_string(),
                );
            }
            "truekeys".to_string()
        }
        (false, true) => "hustler".to_string(),
        (false, false) => {
            if vise_mnk_active && vise_mnk_ini_enabled {
                "vise_mnk".to_string()
            } else {
                warnings.push(
                    "Both TrueKeys and Hustler Built-In KBM (bindings.ini) are disabled — keyboard & mouse will not control gameplay unless you enable one."
                        .to_string(),
                );
                "disabled".to_string()
            }
        }
    };

    KbmArbitrationState {
        active_engine,
        truekeys_dll_active: tk_active,
        truekeys_dll_disabled: tk_disabled,
        truekeys_ini_exists: tk_ini,
        truekeys_vodka_on,
        bindings_ini_exists: bstate.exists,
        bindings_enabled,
        vise_mnk_installed: vise_mnk_active || vise_mnk_disabled,
        vise_mnk_status,
        warnings,
    }
}

pub fn save_bindings_changes(
    ctx: &AppContext,
    options_patch: &BTreeMap<String, String>,
    slots_patch: &BTreeMap<String, String>,
    allow_live_reload: bool,
    seed_defaults_if_empty: bool,
) -> ApiResult<WriteOutcome> {
    let game_running = ctx.locks.is_game_running();
    let snap = ctx.locks.snapshot();

    if game_running {
        if !allow_live_reload {
            return Err(ApiError::locked(
                "Cannot edit bindings.ini while the game is running (unlock live-reload controls to edit hot-reloadable bindings)",
            ));
        }
        if !snap.bindings_active_at_boot {
            return Err(ApiError::locked(
                "Hustler Built-In KBM was not active at boot (`Enabled = 0`), so bindings.ini is not being watched live. Close the game to edit.",
            ));
        }
        for key in options_patch.keys() {
            if RESTART_ONLY_KEYS
                .iter()
                .any(|rk| rk.eq_ignore_ascii_case(key))
            {
                return Err(ApiError::locked(format!(
                    "`{key}` in bindings.ini requires a game restart and cannot be edited while running"
                )));
            }
        }
    }

    // Block turning Enabled=1 while truekeys.dll is active (caller must use switch_kbm_engine).
    if let Some(en_val) = options_patch
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("Enabled"))
        .map(|(_, v)| v)
    {
        if parse_flag(en_val) == Some(true)
            && ctx.paths.bin_mods_dir().join("truekeys.dll").is_file()
        {
            return Err(ApiError::conflict(
                "Cannot set bindings.ini `Enabled = 1` while `bin/mods/truekeys.dll` is active. Use `controls:switch_kbm_engine` to switch cleanly.",
            ));
        }
    }

    let mut ops: Vec<IniOp> = Vec::new();
    for (k, raw_v) in options_patch {
        let meta = BINDINGS_OPTIONS
            .iter()
            .find(|m| {
                m.key.eq_ignore_ascii_case(k)
                    || m.aliases.iter().any(|a| a.eq_ignore_ascii_case(k))
            })
            .ok_or_else(|| ApiError::validation(format!("Unknown bindings.ini option `{k}`")))?;
        let canonical = validate_option(meta, raw_v)?;
        ops.push(IniOp::set(None, meta.key, canonical));
    }

    for (k, raw_v) in slots_patch {
        let meta = BINDINGS_SLOTS
            .iter()
            .find(|m| {
                m.key.eq_ignore_ascii_case(k)
                    || m.aliases.iter().any(|a| a.eq_ignore_ascii_case(k))
            })
            .ok_or_else(|| ApiError::validation(format!("Unknown bindings.ini slot `{k}`")))?;
        let canonical = validate_slot_value(meta, raw_v)?;
        ops.push(IniOp::set(None, meta.key, canonical));
    }

    let path = ctx.paths.bindings_ini();
    let _ = backup::ensure_baseline(&ctx.paths, &path, "bindings_ini");

    // If file only had `Enabled = 0 # truekeys` (no actions) and caller asks to seed defaults before patching:
    if seed_defaults_if_empty {
        let st = read_bindings_state(&ctx.paths);
        if !st.has_explicit_actions && !slots_patch.is_empty() {
            let policy = WritePolicy::live_reloadable(
                "controls",
                "seed_bindings_defaults",
                allow_live_reload,
            );
            atomic_write_bytes(ctx, &path, DEFAULT_BINDINGS_INI.as_bytes(), &policy)?;
        }
    }

    let policy = WritePolicy::live_reloadable(
        "controls",
        "update_bindings_ini",
        allow_live_reload,
    );
    patch_ini_file(ctx, &path, IniPatchMode::Flat, &ops, Eol::Crlf, &policy)
}

/// Safely switches active KBM engine between `"truekeys"` and `"hustler"` (never while running!).
pub fn switch_kbm_engine(ctx: &AppContext, target: &str) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot switch active KBM engine while the game is running",
        ));
    }
    let tk_active = ctx.paths.bin_mods_dir().join("truekeys.dll");
    let tk_disabled_dir = ctx.paths.bin_mods_dir().join(".disabled");
    let tk_disabled = tk_disabled_dir.join("truekeys.dll");
    let bindings_path = ctx.paths.bindings_ini();

    match target.trim().to_ascii_lowercase().as_str() {
        "hustler" => {
            ctx.paths.assert_writable_launcher_target(&tk_active)?;
            ctx.paths.assert_writable_launcher_target(&tk_disabled)?;
            if tk_active.is_file() {
                std::fs::create_dir_all(&tk_disabled_dir)?;
                if tk_disabled.exists() {
                    return Err(ApiError::conflict(
                        "Both bin/mods/truekeys.dll and bin/mods/.disabled/truekeys.dll exist — resolve duplicate first.",
                    ));
                }
                std::fs::rename(&tk_active, &tk_disabled)?;
            }

            let _ = backup::ensure_baseline(&ctx.paths, &bindings_path, "bindings_ini");
            let bstate = read_bindings_state(&ctx.paths);
            let policy = WritePolicy::strict("controls", "switch_to_hustler_kbm");
            if !bstate.exists || !bstate.has_explicit_actions {
                // Seed full default bindings with Enabled = 1
                let seeded = format!("Enabled = 1\r\n{DEFAULT_BINDINGS_INI}");
                atomic_write_bytes(ctx, &bindings_path, seeded.as_bytes(), &policy)?;
            } else {
                patch_ini_file(
                    ctx,
                    &bindings_path,
                    IniPatchMode::Flat,
                    &[IniOp::set(None, "Enabled", "1")],
                    Eol::Crlf,
                    &policy,
                )?;
            }
            Ok(json!({
                "switched_to": "hustler",
                "truekeys_dll_disabled": tk_disabled.is_file(),
                "bindings_enabled": true,
            }))
        }
        "truekeys" => {
            ctx.paths.assert_writable_launcher_target(&tk_active)?;
            ctx.paths.assert_writable_launcher_target(&tk_disabled)?;
            if !tk_active.is_file() {
                if tk_disabled.is_file() {
                    std::fs::rename(&tk_disabled, &tk_active)?;
                } else {
                    return Err(ApiError::preflight(
                        "TrueKeys (`bin/mods/truekeys.dll`) is not installed in bin/mods/ or bin/mods/.disabled/",
                    ));
                }
            }

            let _ = backup::ensure_baseline(&ctx.paths, &bindings_path, "bindings_ini");
            let policy = WritePolicy::strict("controls", "switch_to_truekeys_kbm");
            if bindings_path.is_file() {
                patch_ini_file(
                    ctx,
                    &bindings_path,
                    IniPatchMode::Flat,
                    &[IniOp::set(None, "Enabled", "0")],
                    Eol::Crlf,
                    &policy,
                )?;
            } else {
                atomic_write_bytes(
                    ctx,
                    &bindings_path,
                    b"Enabled = 0  # truekeys\r\n",
                    &policy,
                )?;
            }

            // Also ensure vodka = on in bin/truekeys.ini if present
            let tk_ini = ctx.paths.bin_truekeys_ini();
            if tk_ini.is_file() {
                let _ = backup::ensure_baseline(&ctx.paths, &tk_ini, "truekeys_ini");
                patch_ini_file(
                    ctx,
                    &tk_ini,
                    IniPatchMode::SectionScoped,
                    &[IniOp::set(Some("options"), "vodka", "on")],
                    Eol::Crlf,
                    &policy,
                )?;
            }

            Ok(json!({
                "switched_to": "truekeys",
                "truekeys_dll_active": tk_active.is_file(),
                "bindings_enabled": false,
            }))
        }
        other => Err(ApiError::validation(format!(
            "Unsupported KBM engine `{other}` (expected `truekeys` or `hustler`)"
        ))),
    }
}

pub fn reset_bindings_to_default(ctx: &AppContext, enabled: Option<bool>) -> ApiResult<WriteOutcome> {
    let tk_active = ctx.paths.bin_mods_dir().join("truekeys.dll").is_file();
    let want_enabled = enabled.unwrap_or(!tk_active);
    if want_enabled && tk_active {
        return Err(ApiError::conflict(
            "Cannot reset bindings.ini with Enabled = 1 while bin/mods/truekeys.dll is active.",
        ));
    }
    let path = ctx.paths.bindings_ini();
    let _ = backup::ensure_baseline(&ctx.paths, &path, "bindings_ini");
    let content = if want_enabled {
        format!("Enabled = 1\r\n{DEFAULT_BINDINGS_INI}")
    } else {
        "Enabled = 0  # truekeys\r\n".to_string()
    };
    let policy = WritePolicy::strict("controls", "reset_bindings_default");
    atomic_write_bytes(ctx, &path, content.as_bytes(), &policy)
}

fn validate_option(meta: &BindingsOptionMeta, raw: &str) -> ApiResult<String> {
    let trimmed = raw.trim();
    match meta.kind {
        "bool" => {
            let b = parse_flag(trimmed).ok_or_else(|| {
                ApiError::validation(format!(
                    "Invalid boolean `{trimmed}` for `{}` (expected 0/1/on/off/true/false)",
                    meta.key
                ))
            })?;
            Ok(if b { "1" } else { "0" }.to_string())
        }
        "enum" => {
            let low = trimmed.to_ascii_lowercase();
            let found = meta
                .choices
                .iter()
                .copied()
                .find(|c| c.eq_ignore_ascii_case(&low))
                .ok_or_else(|| {
                    ApiError::validation(format!(
                        "Invalid value `{trimmed}` for `{}` (expected one of: {})",
                        meta.key,
                        meta.choices.join(", ")
                    ))
                })?;
            Ok(found.to_string())
        }
        "float" => {
            let val: f64 = trimmed.parse().map_err(|_| {
                ApiError::validation(format!("Invalid float `{trimmed}` for `{}`", meta.key))
            })?;
            if !val.is_finite() {
                return Err(ApiError::validation(format!(
                    "Non-finite number for `{}`",
                    meta.key
                )));
            }
            if let Some(min) = meta.min {
                if val < min {
                    return Err(ApiError::validation(format!(
                        "`{}` must be >= {min} (got {val})",
                        meta.key
                    )));
                }
            }
            if let Some(max) = meta.max {
                if val > max {
                    return Err(ApiError::validation(format!(
                        "`{}` must be <= {max} (got {val})",
                        meta.key
                    )));
                }
            }
            Ok(trimmed.to_string())
        }
        "int" => {
            let val: i64 = trimmed.parse().map_err(|_| {
                ApiError::validation(format!("Invalid integer `{trimmed}` for `{}`", meta.key))
            })?;
            if let Some(min) = meta.min {
                if (val as f64) < min {
                    return Err(ApiError::validation(format!(
                        "`{}` must be >= {} (got {val})",
                        meta.key, min as i64
                    )));
                }
            }
            if let Some(max) = meta.max {
                if (val as f64) > max {
                    return Err(ApiError::validation(format!(
                        "`{}` must be <= {} (got {val})",
                        meta.key, max as i64
                    )));
                }
            }
            Ok(val.to_string())
        }
        _ => Ok(trimmed.to_string()),
    }
}

fn validate_slot_value(meta: &BindingsSlotMeta, raw: &str) -> ApiResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("unbound")
        || trimmed.eq_ignore_ascii_case("off")
    {
        return Ok("none".to_string());
    }
    let parts: Vec<&str> = trimmed.split(',').map(|p| p.trim()).filter(|p| !p.is_empty()).collect();
    if !meta.multi_key && parts.len() > 1 {
        return Err(ApiError::validation(format!(
            "`{}` is a single-key slot and accepts only one key (got `{trimmed}`)",
            meta.key
        )));
    }
    let mut canonical_parts = Vec::with_capacity(parts.len());
    for part in parts {
        let def = vk_map::lookup_by_any_name(part).ok_or_else(|| {
            ApiError::validation(format!("Unknown key `{part}` for bindings.ini `{}`", meta.key))
        })?;
        if vk_map::is_hustler_program_key(def.vk) {
            return Err(ApiError::validation(format!(
                "Key `{}` is reserved by Hustler (F5–F10 cannot be bound in bindings.ini)",
                def.hustler_name
            )));
        }
        if def.is_synthetic_truekeys {
            return Err(ApiError::validation(format!(
                "Synthetic key `{}` cannot be bound in bindings.ini",
                def.truekeys_name
            )));
        }
        canonical_parts.push(def.hustler_name.to_string());
    }
    Ok(canonical_parts.join(", "))
}

pub fn parse_flag(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}
