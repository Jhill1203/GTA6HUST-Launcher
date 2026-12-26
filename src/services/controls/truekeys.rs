use crate::core::backup;
use crate::core::config_io::{WriteOutcome, WritePolicy, atomic_write_bytes};
use crate::core::ini_patch::{Eol, detect_bom_and_eol};
use crate::core::paths::LauncherPaths;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::controls::vk_map;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct TrueKeysStatus {
    pub exists: bool,
    pub version: Option<String>,
    pub loads: Option<u64>,
    pub problems: u64,
    pub problem_lines: Vec<String>,
    pub raw: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrueKeysActionName {
    pub id_hex: String,
    /// Action token as used in `truekeys.ini` (without `INPUT_` prefix).
    pub action: String,
    pub full_name: String,
    pub mapped: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrueKeysSectionEntry {
    pub line_index: usize,
    pub key: String,
    pub value: String,
    pub tokens: Vec<String>,
    pub comment: Option<String>,
    pub in_generated_block: bool,
    pub is_synthetic_key: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrueKeysSectionView {
    pub name: String,
    pub parent: Option<String>,
    pub header_line: usize,
    pub entries: Vec<TrueKeysSectionEntry>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct TrueKeysSettingMeta {
    pub section: &'static str, // "options" | "mouse"
    pub key: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    pub kind: &'static str, // "bool_tf" | "bool_onoff" | "float" | "int" | "enum" | "key" | "text"
    pub default_value: &'static str,
    pub choices: &'static [&'static str],
    pub min: Option<f64>,
    pub max: Option<f64>,
}

pub const TRUEKEYS_MOUSE_META: &[TrueKeysSettingMeta] = &[
    TrueKeysSettingMeta { section: "mouse", key: "camera", label: "Mouse Camera Mode", about: "native: 1:1 direct camera look; direct: heading/pitch requests; look: stick look; off: untouched.", kind: "enum", default_value: "native", choices: &["native", "direct", "look", "off"], min: None, max: None },
    TrueKeysSettingMeta { section: "mouse", key: "sensitivity", label: "Look Sensitivity", about: "Base camera mouse sensitivity multiplier.", kind: "float", default_value: "1.0", choices: &[], min: Some(0.05), max: Some(20.0) },
    TrueKeysSettingMeta { section: "mouse", key: "aim_sensitivity", label: "Aim Sensitivity Multiplier", about: "Multiplier applied while aiming (aim_key held).", kind: "float", default_value: "0.7", choices: &[], min: Some(0.05), max: Some(10.0) },
    TrueKeysSettingMeta { section: "mouse", key: "vehicle_sensitivity", label: "Vehicle Camera Sensitivity", about: "Camera sensitivity multiplier inside vehicles.", kind: "float", default_value: "1.0", choices: &[], min: Some(0.05), max: Some(10.0) },
    TrueKeysSettingMeta { section: "mouse", key: "wheel_sensitivity", label: "Wheel / Minigame Pointer Speed", about: "Mouse speed in weapon wheel, lockpick, and safe cable minigames.", kind: "float", default_value: "1.0", choices: &[], min: Some(0.05), max: Some(10.0) },
    TrueKeysSettingMeta { section: "mouse", key: "vertical_sensitivity", label: "Vertical Sensitivity Ratio", about: "Vertical turning relative to horizontal (0.5 = half vertical speed).", kind: "float", default_value: "1.0", choices: &[], min: Some(0.05), max: Some(5.0) },
    TrueKeysSettingMeta { section: "mouse", key: "invert_y", label: "Invert Mouse Y", about: "Inverts vertical camera movement.", kind: "bool_tf", default_value: "false", choices: &["false", "true"], min: None, max: None },
    TrueKeysSettingMeta { section: "mouse", key: "zoom_scale", label: "Scale Sensitivity by Scope Zoom", about: "Slows turning proportionally when scoped or using binoculars.", kind: "bool_tf", default_value: "true", choices: &["false", "true"], min: None, max: None },
    TrueKeysSettingMeta { section: "mouse", key: "no_coast", label: "Disable Stick Look Coasting", about: "Zeroes camera stick ramp after look updates (for hosts that also feed stick).", kind: "bool_tf", default_value: "false", choices: &["false", "true"], min: None, max: None },
    TrueKeysSettingMeta { section: "mouse", key: "vehicle_auto_center", label: "Vehicle Camera Auto-Center", about: "off: stays where left; on: game default swing-back; auto: swings back 1.5s after motion.", kind: "enum", default_value: "off", choices: &["off", "auto", "on"], min: None, max: None },
    TrueKeysSettingMeta { section: "mouse", key: "menu_hover", label: "Menu Hover Focus", about: "Item under the mouse automatically receives menu focus.", kind: "bool_tf", default_value: "true", choices: &["false", "true"], min: None, max: None },
    TrueKeysSettingMeta { section: "mouse", key: "menu_click_on_item", label: "Menu Click Only Over Item", about: "Left click only confirms when hovering an actual menu item.", kind: "bool_tf", default_value: "true", choices: &["false", "true"], min: None, max: None },
    TrueKeysSettingMeta { section: "mouse", key: "menu_cursor", label: "Show Windows Cursor in Menus", about: "Displays and frees the Windows cursor in menus and world map.", kind: "bool_tf", default_value: "true", choices: &["false", "true"], min: None, max: None },
    TrueKeysSettingMeta { section: "mouse", key: "confine_cursor", label: "Confine Cursor to Game Window", about: "Prevents cursor from escaping to another monitor in menus/map (Alt+Tab releases).", kind: "bool_tf", default_value: "true", choices: &["false", "true"], min: None, max: None },
    TrueKeysSettingMeta { section: "mouse", key: "menu_pointer_speed", label: "Menu Pointer Speed", about: "Speed multiplier for TrueKeys fallback menu pointer.", kind: "float", default_value: "1.0", choices: &[], min: Some(0.1), max: Some(10.0) },
    TrueKeysSettingMeta { section: "mouse", key: "phone_navigation_sensitivity", label: "Phone Mouse Navigation", about: "Turns mouse motion into phone focus steps (0 = keyboard only).", kind: "float", default_value: "0", choices: &[], min: Some(0.0), max: Some(10.0) },
];

pub const TRUEKEYS_OPTIONS_META: &[TrueKeysSettingMeta] = &[
    TrueKeysSettingMeta { section: "options", key: "aim_key", label: "Aim Layer Key", about: "Key that activates the [aim] layer while held on foot.", kind: "key", default_value: "Mouse2", choices: &[], min: None, max: None },
    TrueKeysSettingMeta { section: "options", key: "tap_ms", label: "Tap Pulse Duration (ms)", about: "Duration an action stays active for tap:/short: bindings.", kind: "int", default_value: "120", choices: &[], min: Some(20.0), max: Some(1000.0) },
    TrueKeysSettingMeta { section: "options", key: "hold_ms", label: "Hold Threshold (ms)", about: "Hold duration distinguishing short: vs hold: bindings.", kind: "int", default_value: "220", choices: &[], min: Some(50.0), max: Some(2000.0) },
    TrueKeysSettingMeta { section: "options", key: "wheel_ms", label: "Scroll Notch Pulse (ms)", about: "Duration a single scroll-wheel notch holds its bound action.", kind: "int", default_value: "120", choices: &[], min: Some(20.0), max: Some(1000.0) },
    TrueKeysSettingMeta { section: "options", key: "wheel_gap_ms", label: "Scroll Notch Gap (ms)", about: "Optional minimum gap between sequential wheel notch pulses.", kind: "int", default_value: "", choices: &[], min: Some(0.0), max: Some(1000.0) },
    TrueKeysSettingMeta { section: "options", key: "throttle_reset_ms", label: "Throttle Reset Delay (ms)", about: "Optional auto-reset delay for partial throttle meter.", kind: "int", default_value: "", choices: &[], min: Some(0.0), max: Some(30000.0) },
    TrueKeysSettingMeta { section: "options", key: "pressure_key", label: "Trigger Pressure Meter Key", about: "Tap or hold + move mouse to adjust analog trigger/throttle pressure (empty = off).", kind: "key", default_value: "LAlt", choices: &[], min: None, max: None },
    TrueKeysSettingMeta { section: "options", key: "pressure_note", label: "Show Pressure Key Hint", about: "Shows a brief in-game reminder of pressure_key on world load.", kind: "bool_onoff", default_value: "on", choices: &["off", "on"], min: None, max: None },
    TrueKeysSettingMeta { section: "options", key: "pressure_counts", label: "Pressure Meter Mouse Range", about: "Mouse counts from 0% to 100% pressure (lower = faster).", kind: "int", default_value: "500", choices: &[], min: Some(50.0), max: Some(5000.0) },
    TrueKeysSettingMeta { section: "options", key: "pressure_actions", label: "Pressure-Controlled Actions", about: "Space-separated game actions whose analog strength follows the pressure meter.", kind: "text", default_value: "SCRIPT_LT SCRIPT_RT CONTEXT_LT CONTEXT_RT", choices: &[], min: None, max: None },
    TrueKeysSettingMeta { section: "options", key: "host_pad", label: "Controller Handover Mode", about: "auto: seamlessly switch between KBM & controller; ignore: KBM only; keep: always pass host pad.", kind: "enum", default_value: "auto", choices: &["auto", "ignore", "keep"], min: None, max: None },
    TrueKeysSettingMeta { section: "options", key: "vodka", label: "VODKA / Hustler Auto-Arbitration", about: "Automatically sets Enabled = 0 in bindings.ini so Hustler built-in KBM does not collide with TrueKeys.", kind: "bool_onoff", default_value: "on", choices: &["off", "on"], min: None, max: None },
    TrueKeysSettingMeta { section: "options", key: "log", label: "Diagnostic Logging", about: "Writes truekeys-run<N>.log beside the game (leave off for best frame times).", kind: "bool_onoff", default_value: "off", choices: &["off", "on"], min: None, max: None },
    TrueKeysSettingMeta { section: "options", key: "log_reads", label: "Log Minigame Input Reads", about: "Logs analog action reads during minigames when log = on.", kind: "bool_onoff", default_value: "off", choices: &["off", "on"], min: None, max: None },
    TrueKeysSettingMeta { section: "options", key: "map_pan_speed", label: "Map WASD Pan Speed (px/s)", about: "Maximum WASD panning speed on the world map.", kind: "int", default_value: "300", choices: &[], min: Some(50.0), max: Some(3000.0) },
    TrueKeysSettingMeta { section: "options", key: "map_cursor_speed", label: "Map Cursor Speed", about: "Optional cursor speed multiplier on the world map.", kind: "float", default_value: "", choices: &[], min: Some(0.1), max: Some(10.0) },
    TrueKeysSettingMeta { section: "options", key: "map_click_slop", label: "Map Click Slop (counts)", about: "Max mouse travel while clicking map that still counts as waypoint click vs drag.", kind: "int", default_value: "30", choices: &[], min: Some(0.0), max: Some(500.0) },
    TrueKeysSettingMeta { section: "options", key: "map_drag_invert", label: "Invert Map Drag", about: "Reverses map drag direction.", kind: "bool_onoff", default_value: "off", choices: &["off", "on"], min: None, max: None },
    TrueKeysSettingMeta { section: "options", key: "map_wheel_invert", label: "Invert Map Zoom Wheel", about: "Reverses scroll-wheel zoom direction on world map.", kind: "bool_onoff", default_value: "off", choices: &["off", "on"], min: None, max: None },
    TrueKeysSettingMeta { section: "options", key: "write_watch", label: "F8 Weapon Write Watch (Debug)", about: "Uses debug registers on F8 timeline recording to watch weapon writes (leave off normally).", kind: "bool_onoff", default_value: "off", choices: &["off", "on"], min: None, max: None },
];

/// Typed Simple-Mode Action Binding Descriptors (#21.4, #26).
#[derive(Debug, Clone, Copy)]
pub enum ActionDescriptorKind {
    DirectNativeToken {
        actions: &'static [&'static str],
    },
    SectionKey {
        section: &'static str,
        match_token: &'static str,
    },
    PairedNativeAndAlias {
        pair_id: &'static str,
    },
    MultiSectionAlias {
        multi_id: &'static str,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct ActionBindingDescriptor {
    pub id: &'static str,
    pub category: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    pub kind: ActionDescriptorKind,
}

impl ActionBindingDescriptor {
    pub fn descriptor_kind_name(&self) -> &'static str {
        match self.kind {
            ActionDescriptorKind::DirectNativeToken { .. } => "DirectNativeToken",
            ActionDescriptorKind::SectionKey { .. } => "SectionKey",
            ActionDescriptorKind::PairedNativeAndAlias { .. } => "PairedNativeAndAlias",
            ActionDescriptorKind::MultiSectionAlias { .. } => "MultiSectionAlias",
        }
    }
}

pub const SIMPLE_DESCRIPTORS: &[ActionBindingDescriptor] = &[
    // On Foot
    ActionBindingDescriptor { id: "walk_forward", category: "on_foot", label: "Move Forward", about: "Walk / run forward on foot.", kind: ActionDescriptorKind::SectionKey { section: "foot", match_token: "@LS_UP" } },
    ActionBindingDescriptor { id: "walk_backward", category: "on_foot", label: "Move Backward", about: "Walk / run backward on foot.", kind: ActionDescriptorKind::SectionKey { section: "foot", match_token: "@LS_DOWN" } },
    ActionBindingDescriptor { id: "walk_left", category: "on_foot", label: "Strafe Left", about: "Move left on foot.", kind: ActionDescriptorKind::SectionKey { section: "foot", match_token: "@LS_LEFT" } },
    ActionBindingDescriptor { id: "walk_right", category: "on_foot", label: "Strafe Right", about: "Move right on foot.", kind: ActionDescriptorKind::SectionKey { section: "foot", match_token: "@LS_RIGHT" } },
    ActionBindingDescriptor { id: "jump", category: "on_foot", label: "Jump / Climb", about: "Native on-foot jump & vault.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["JUMP"] } },
    ActionBindingDescriptor { id: "crouch_dive", category: "on_foot", label: "Crouch / Swim Dive", about: "Crouch on foot and dive while swimming.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["DUCK", "DIVE"] } },
    ActionBindingDescriptor { id: "sprint", category: "on_foot", label: "Sprint", about: "Sprint on foot and on bicycles.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["SPRINT", "VEH_PUSHBIKE_SPRINT_ALT"] } },
    ActionBindingDescriptor { id: "rest_scenario", category: "on_foot", label: "Dynamic Rest", about: "Dedicated rest prompt key (separated from crouch).", kind: ActionDescriptorKind::DirectNativeToken { actions: &["DYNAMIC_REST_SCENARIO"] } },
    ActionBindingDescriptor { id: "enter_vehicle", category: "on_foot", label: "Enter Vehicle / Quick Swap", about: "Enter vehicle, quick swap weapon, or detach parachute.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["ENTER", "QUICK_SWAP_WEAPON", "PARACHUTE_DETACH"] } },
    ActionBindingDescriptor { id: "interact_loot_carry", category: "on_foot", label: "Interact / Pickup / Loot / Carry", about: "Synchronizes short-press pickup (F21), hold carry/interact (F22), vehicle talk, and VTOL across all states.", kind: ActionDescriptorKind::MultiSectionAlias { multi_id: "interact_f21_f22" } },
    ActionBindingDescriptor { id: "focus_mode", category: "on_foot", label: "Focus / Special Ability", about: "Synchronizes native SPECIAL_ABILITY with synthetic F14 dual-key hold (L3+R3).", kind: ActionDescriptorKind::PairedNativeAndAlias { pair_id: "focus_mode" } },
    ActionBindingDescriptor { id: "camera_view", category: "on_foot", label: "Switch Camera View", about: "Cycles third-person camera distance (aliases synthetic F20).", kind: ActionDescriptorKind::SectionKey { section: "common", match_token: "key:F20" } },
    ActionBindingDescriptor { id: "look_behind", category: "on_foot", label: "Look Behind", about: "Look behind camera on foot and in vehicles.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["LOOK_BEHIND"] } },
    ActionBindingDescriptor { id: "phone", category: "on_foot", label: "Cellphone / Waink", about: "Tap opens cellphone; hold opens Waink camera app.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["PHONE"] } },
    ActionBindingDescriptor { id: "radar", category: "on_foot", label: "Radar / Reveal HUD", about: "Tap toggles minimap mode; hold shows nearby locations.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["SELECT_RADAR_MODE", "MAINTAIN_RADAR_MODE", "REVEAL_HUD"] } },
    ActionBindingDescriptor { id: "ping", category: "on_foot", label: "Ping", about: "Ping target or point of interest.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["PING"] } },
    ActionBindingDescriptor { id: "greet_positive", category: "on_foot", label: "Greet / Positive Reply", about: "Greet people or respond positively to prompts.", kind: ActionDescriptorKind::SectionKey { section: "foot", match_token: "INTERACT_LOCKON_POS" } },
    ActionBindingDescriptor { id: "taunt_negative", category: "on_foot", label: "Taunt / Negative Reply", about: "Antagonize people or respond negatively to prompts.", kind: ActionDescriptorKind::SectionKey { section: "foot", match_token: "INTERACT_LOCKON_NEG" } },
    ActionBindingDescriptor { id: "radio_menu_foot", category: "on_foot", label: "World Radio Menu (On Foot)", about: "Hold next to an on-foot radio to open the radio layer.", kind: ActionDescriptorKind::SectionKey { section: "foot", match_token: "layer:radio" } },

    // Combat & Aim
    ActionBindingDescriptor { id: "shoot", category: "combat_aim", label: "Shoot / Draw Weapon", about: "Fire equipped firearm or draw weapon.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["ATTACK", "DRAW_WEAPON"] } },
    ActionBindingDescriptor { id: "aim", category: "combat_aim", label: "Aim / Lock-On", about: "Synchronizes native AIM with [options] aim_key layer trigger.", kind: ActionDescriptorKind::PairedNativeAndAlias { pair_id: "aim" } },
    ActionBindingDescriptor { id: "aim_down_sight", category: "combat_aim", label: "Aim Down Sights (ADS)", about: "Toggle iron sights / scope view while aiming (aliases synthetic F19).", kind: ActionDescriptorKind::SectionKey { section: "aim", match_token: "key:F19" } },
    ActionBindingDescriptor { id: "switch_shoulder", category: "combat_aim", label: "Switch Camera Shoulder", about: "Swap left/right shoulder while aiming (aliases synthetic F16).", kind: ActionDescriptorKind::SectionKey { section: "aim", match_token: "key:F16" } },
    ActionBindingDescriptor { id: "scope_zoom_in", category: "combat_aim", label: "Scope / Binoculars Zoom In", about: "Zoom in while aiming through scope or binoculars (aliases F17).", kind: ActionDescriptorKind::SectionKey { section: "aim", match_token: "key:F17" } },
    ActionBindingDescriptor { id: "scope_zoom_out", category: "combat_aim", label: "Scope / Binoculars Zoom Out", about: "Zoom out while aiming through scope or binoculars (aliases F18).", kind: ActionDescriptorKind::SectionKey { section: "aim", match_token: "key:F18" } },
    ActionBindingDescriptor { id: "reload_melee", category: "combat_aim", label: "Reload / Grapple / Gun Melee", about: "Synchronizes native RELOAD/MELEE_GRAPPLE with on-foot melee hit (synthetic F23).", kind: ActionDescriptorKind::PairedNativeAndAlias { pair_id: "reload_melee" } },
    ActionBindingDescriptor { id: "melee_attack", category: "combat_aim", label: "Unarmed / Melee Strike", about: "Punch or swing melee weapon while no gun is equipped (aliases F23).", kind: ActionDescriptorKind::SectionKey { section: "melee", match_token: "key:F23" } },
    ActionBindingDescriptor { id: "cover", category: "combat_aim", label: "Take Cover", about: "Snap to or exit nearby cover.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["COVER"] } },
    ActionBindingDescriptor { id: "weapon_wheel", category: "combat_aim", label: "Weapon Wheel", about: "Synchronizes OPEN_WHEEL_MENU with synthetic F13 hold and updates [foot] holster alias.", kind: ActionDescriptorKind::PairedNativeAndAlias { pair_id: "weapon_wheel" } },
    ActionBindingDescriptor { id: "holster_weapon", category: "combat_aim", label: "Holster / Unholster Weapon", about: "Quick tap of weapon wheel key to holster.", kind: ActionDescriptorKind::PairedNativeAndAlias { pair_id: "holster" } },
    ActionBindingDescriptor { id: "quick_throw", category: "combat_aim", label: "Quick Throw", about: "Throw equipped throwable without switching weapon.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["QUICK_THROW", "QUICK_THROW_AIM"] } },
    ActionBindingDescriptor { id: "detonate", category: "combat_aim", label: "Detonate Explosives", about: "Detonate planted sticky bombs / explosives.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["DETONATE"] } },
    ActionBindingDescriptor { id: "prev_weapon", category: "combat_aim", label: "Previous Weapon", about: "Cycle to previous weapon on foot.", kind: ActionDescriptorKind::SectionKey { section: "foot", match_token: "weapon:prev" } },
    ActionBindingDescriptor { id: "next_weapon", category: "combat_aim", label: "Next Weapon", about: "Cycle to next weapon on foot.", kind: ActionDescriptorKind::SectionKey { section: "foot", match_token: "weapon:next" } },
    ActionBindingDescriptor { id: "weapon_slot_1", category: "combat_aim", label: "Weapon Slot 1 (Unarmed)", about: "Equip unarmed slot.", kind: ActionDescriptorKind::SectionKey { section: "foot", match_token: "weapon:1" } },
    ActionBindingDescriptor { id: "weapon_slot_2", category: "combat_aim", label: "Weapon Slot 2 (Melee)", about: "Equip melee weapon slot.", kind: ActionDescriptorKind::SectionKey { section: "foot", match_token: "weapon:2" } },
    ActionBindingDescriptor { id: "weapon_slot_3", category: "combat_aim", label: "Weapon Slot 3 (Sidearms)", about: "Equip sidearms slot.", kind: ActionDescriptorKind::SectionKey { section: "foot", match_token: "weapon:3" } },
    ActionBindingDescriptor { id: "weapon_slot_4", category: "combat_aim", label: "Weapon Slot 4 (Gadgets)", about: "Equip gadgets (binoculars, flashlight, fishing rod).", kind: ActionDescriptorKind::SectionKey { section: "foot", match_token: "weapon:4" } },
    ActionBindingDescriptor { id: "weapon_slot_5", category: "combat_aim", label: "Weapon Slot 5 (Long Guns)", about: "Equip long guns slot.", kind: ActionDescriptorKind::SectionKey { section: "foot", match_token: "weapon:5" } },
    ActionBindingDescriptor { id: "weapon_slot_6", category: "combat_aim", label: "Weapon Slot 6 (Heavy / Throwables)", about: "Equip other firearms / throwables.", kind: ActionDescriptorKind::SectionKey { section: "foot", match_token: "weapon:6" } },

    // Vehicle
    ActionBindingDescriptor { id: "veh_throttle", category: "vehicle", label: "Accelerate / Throttle Up", about: "Synchronizes car pressure throttle ([vehicle]), boat/aircraft throttle ([native]), and bicycle pedal ([bicycle]).", kind: ActionDescriptorKind::PairedNativeAndAlias { pair_id: "veh_throttle" } },
    ActionBindingDescriptor { id: "veh_brake", category: "vehicle", label: "Brake / Reverse / Throttle Down", about: "Synchronizes native vehicle brake with lockpick/hotwire down in [vehicle].", kind: ActionDescriptorKind::PairedNativeAndAlias { pair_id: "veh_brake" } },
    ActionBindingDescriptor { id: "veh_steer_left", category: "vehicle", label: "Steer Left", about: "Synchronizes steering left across [vehicle] and [boat].", kind: ActionDescriptorKind::MultiSectionAlias { multi_id: "veh_steer_left" } },
    ActionBindingDescriptor { id: "veh_steer_right", category: "vehicle", label: "Steer Right", about: "Synchronizes steering right across [vehicle] and [boat].", kind: ActionDescriptorKind::MultiSectionAlias { multi_id: "veh_steer_right" } },
    ActionBindingDescriptor { id: "veh_exit", category: "vehicle", label: "Exit Vehicle", about: "Exit current vehicle.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["VEH_EXIT"] } },
    ActionBindingDescriptor { id: "veh_handbrake", category: "vehicle", label: "Handbrake / Bike Jump", about: "Vehicle handbrake and bicycle bunny hop.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["VEH_HANDBRAKE", "VEH_HANDBRAKE_ALT", "VEH_PUSHBIKE_JUMP"] } },
    ActionBindingDescriptor { id: "veh_duck", category: "vehicle", label: "Duck in Vehicle", about: "Duck behind steering wheel while driving.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["VEH_DUCK"] } },
    ActionBindingDescriptor { id: "veh_horn", category: "vehicle", label: "Horn", about: "Synchronizes native VEH_HORN and [vehicle] horn prompt binding.", kind: ActionDescriptorKind::PairedNativeAndAlias { pair_id: "veh_horn" } },
    ActionBindingDescriptor { id: "veh_nitro", category: "vehicle", label: "Vehicle Nitro / Boost", about: "Synchronizes native VEH_CAR_BOOST with [vehicle] boost+horn combo.", kind: ActionDescriptorKind::PairedNativeAndAlias { pair_id: "veh_nitro" } },
    ActionBindingDescriptor { id: "veh_headlights", category: "vehicle", label: "Headlights / Bike Bell", about: "Synchronizes native headlights with [vehicle] negative reply alias.", kind: ActionDescriptorKind::PairedNativeAndAlias { pair_id: "veh_headlights" } },
    ActionBindingDescriptor { id: "veh_fire", category: "vehicle", label: "Vehicle Fire / Drive-By Shoot", about: "Fire weapon from vehicle.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["VEH_ATTACK", "VEH_CAR_ATTACK", "VEH_PASSENGER_ATTACK", "VEH_FLY_ATTACK", "VEH_PLANE_ATTACK", "VEH_BOAT_ATTACK", "VEH_ARTICULATED_ARM_ATTACHMENT"] } },
    ActionBindingDescriptor { id: "veh_aim", category: "vehicle", label: "Vehicle Aim / Drive-By Aim", about: "Aim weapon from vehicle.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["VEH_AIM", "VEH_CAR_AIM", "VEH_PASSENGER_AIM", "VEH_BOAT_AIM", "VEH_PLANE_AIM"] } },
    ActionBindingDescriptor { id: "veh_radio_menu", category: "vehicle", label: "Vehicle & Radio Menu", about: "Toggle vehicle/radio menu while driving.", kind: ActionDescriptorKind::SectionKey { section: "vehicle", match_token: "toggle:layer:radio" } },
    ActionBindingDescriptor { id: "veh_radio_prev", category: "vehicle", label: "Previous Radio Station", about: "Step to previous radio station in vehicle.", kind: ActionDescriptorKind::SectionKey { section: "vehicle", match_token: "HUD_QUICK_SELECT_AUDIO_SELECTION_PREV" } },
    ActionBindingDescriptor { id: "veh_radio_next", category: "vehicle", label: "Next Radio Station", about: "Step to next radio station in vehicle.", kind: ActionDescriptorKind::SectionKey { section: "vehicle", match_token: "HUD_QUICK_SELECT_AUDIO_SELECTION_NEXT" } },
    ActionBindingDescriptor { id: "veh_lean_forward", category: "vehicle", label: "Bike Lean Forward", about: "Lean forward on motorbikes and bicycles.", kind: ActionDescriptorKind::SectionKey { section: "vehicle", match_token: "pad:LS_UP" } },
    ActionBindingDescriptor { id: "veh_lean_back", category: "vehicle", label: "Bike Lean Back", about: "Lean back on motorbikes and bicycles.", kind: ActionDescriptorKind::SectionKey { section: "vehicle", match_token: "pad:LS_DOWN" } },
    ActionBindingDescriptor { id: "veh_prev_weapon", category: "vehicle", label: "Previous Vehicle Weapon", about: "Cycle previous drive-by weapon.", kind: ActionDescriptorKind::SectionKey { section: "vehicle", match_token: "VEH_SELECT_PREV_WEAPON" } },
    ActionBindingDescriptor { id: "veh_next_weapon", category: "vehicle", label: "Next Vehicle Weapon", about: "Cycle next drive-by weapon.", kind: ActionDescriptorKind::SectionKey { section: "vehicle", match_token: "VEH_SELECT_NEXT_WEAPON" } },

    // Aircraft
    ActionBindingDescriptor { id: "air_pitch_down", category: "aircraft", label: "Aircraft Pitch Forward / Down", about: "Synchronizes @PITCH_DOWN across both [heli] and [plane].", kind: ActionDescriptorKind::MultiSectionAlias { multi_id: "air_pitch_down" } },
    ActionBindingDescriptor { id: "air_pitch_up", category: "aircraft", label: "Aircraft Pitch Back / Up", about: "Synchronizes @PITCH_UP across both [heli] and [plane].", kind: ActionDescriptorKind::MultiSectionAlias { multi_id: "air_pitch_up" } },
    ActionBindingDescriptor { id: "air_roll_left", category: "aircraft", label: "Aircraft Roll Left", about: "Synchronizes @ROLL_LEFT across both [heli] and [plane].", kind: ActionDescriptorKind::MultiSectionAlias { multi_id: "air_roll_left" } },
    ActionBindingDescriptor { id: "air_roll_right", category: "aircraft", label: "Aircraft Roll Right", about: "Synchronizes @ROLL_RIGHT across both [heli] and [plane].", kind: ActionDescriptorKind::MultiSectionAlias { multi_id: "air_roll_right" } },
    ActionBindingDescriptor { id: "air_yaw_left", category: "aircraft", label: "Aircraft Rudder / Yaw Left", about: "Native helicopter and plane rudder left.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["VEH_FLY_YAW_LEFT", "VEH_PLANE_YAW_LEFT"] } },
    ActionBindingDescriptor { id: "air_yaw_right", category: "aircraft", label: "Aircraft Rudder / Yaw Right", about: "Native helicopter and plane rudder right.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["VEH_FLY_YAW_RIGHT", "VEH_PLANE_YAW_RIGHT"] } },
    ActionBindingDescriptor { id: "air_target_left", category: "aircraft", label: "Aircraft Target Left", about: "Cycle homing missile target left.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["VEH_FLY_SELECT_TARGET_LEFT"] } },
    ActionBindingDescriptor { id: "air_target_right", category: "aircraft", label: "Aircraft Target Right", about: "Cycle homing missile target right.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["VEH_FLY_SELECT_TARGET_RIGHT"] } },

    // Menu & Map
    ActionBindingDescriptor { id: "map_open", category: "menu_map", label: "World Map", about: "Open world map directly.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["MAP"] } },
    ActionBindingDescriptor { id: "pause_menu", category: "menu_map", label: "Pause Menu", about: "Open pause menu.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["FRONTEND_PAUSE"] } },
    ActionBindingDescriptor { id: "pause_alt", category: "menu_map", label: "Pause Menu (Alt Key)", about: "Secondary key for pause menu (aliases Esc).", kind: ActionDescriptorKind::SectionKey { section: "common", match_token: "key:Esc" } },
    ActionBindingDescriptor { id: "menu_accept", category: "menu_map", label: "Menu Accept (Primary)", about: "Native menu confirm / skip cutscene.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["FRONTEND_ACCEPT", "GAME_MENU_ACCEPT", "FRONTEND_RDOWN", "SKIP_CUTSCENE"] } },
    ActionBindingDescriptor { id: "menu_cancel", category: "menu_map", label: "Menu Back / Cancel (Primary)", about: "Native menu back / cancel.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["FRONTEND_CANCEL", "GAME_MENU_CANCEL", "FRONTEND_RRIGHT"] } },
    ActionBindingDescriptor { id: "menu_tab_prev", category: "menu_map", label: "Menu Previous Tab", about: "Switch menu tab left (aliases synthetic F13).", kind: ActionDescriptorKind::SectionKey { section: "menu", match_token: "key:F13" } },
    ActionBindingDescriptor { id: "menu_tab_next", category: "menu_map", label: "Menu Next Tab", about: "Switch menu tab right.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["FRONTEND_RB", "GAME_MENU_TAB_RIGHT"] } },
    ActionBindingDescriptor { id: "menu_option_x", category: "menu_map", label: "Menu Option (X)", about: "Secondary menu option / add map marker.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["FRONTEND_X", "FRONTEND_RLEFT", "GAME_MENU_OPTION"] } },
    ActionBindingDescriptor { id: "menu_delete", category: "menu_map", label: "Menu Delete", about: "Delete item in menus.", kind: ActionDescriptorKind::DirectNativeToken { actions: &["FRONTEND_DELETE"] } },
    ActionBindingDescriptor { id: "map_add_marker", category: "menu_map", label: "Map Add Marker (Mouse Alias)", about: "Quick mouse button to place a map POI marker.", kind: ActionDescriptorKind::SectionKey { section: "map", match_token: "key:R" } },
];

#[derive(Debug, Clone, Serialize)]
pub struct SimpleBindingView {
    pub id: String,
    pub category: String,
    pub label: String,
    pub about: String,
    pub descriptor_kind: String,
    pub key: Option<String>,
    pub display_label: String,
    pub custom_fallback: bool,
    pub custom_reason: Option<String>,
    pub linked_sections: Vec<String>,
    pub extra_aliases: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SimpleRebindOp {
    pub id: String,
    pub key: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ExpertOp {
    UpdateLine {
        line_index: usize,
        key: String,
        value: String,
        #[serde(default)]
        force_synthetic: bool,
        #[serde(default)]
        force_generated: bool,
    },
    AddLine {
        section: String,
        key: String,
        value: String,
    },
    DeleteLine {
        line_index: usize,
        #[serde(default)]
        force_synthetic: bool,
        #[serde(default)]
        force_generated: bool,
    },
}

// ============================================================================
// Lossless Span-Based TrueKeys Document AST
// ============================================================================

#[derive(Debug, Clone)]
enum TkLineKind {
    BlankOrComment,
    SectionHeader { name: String, parent: Option<String> },
    Entry {
        key: String,
        value: String,
        comment: Option<String>,
        sep_before_eq: String,
        sep_after_eq: String,
        ws_before_comment: String,
    },
}

#[derive(Debug, Clone)]
struct TkLine {
    raw: String,
    section: Option<String>,
    in_generated_block: bool,
    kind: TkLineKind,
}

#[derive(Debug, Clone)]
pub struct TrueKeysDoc {
    has_bom: bool,
    eol: Eol,
    had_trailing_newline: bool,
    lines: Vec<TkLine>,
}

impl TrueKeysDoc {
    pub fn parse(bytes: &[u8]) -> Self {
        let (has_bom, eol) = detect_bom_and_eol(bytes, Eol::Crlf);
        let body = if has_bom { &bytes[3..] } else { bytes };
        let text = String::from_utf8_lossy(body);
        let had_trailing_newline = body.ends_with(b"\n") || body.is_empty();

        let mut raw_lines: Vec<String> = if body.is_empty() {
            Vec::new()
        } else {
            text.split('\n')
                .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
                .collect()
        };
        if had_trailing_newline && raw_lines.last().is_some_and(|l| l.is_empty()) {
            raw_lines.pop();
        }

        let mut lines = Vec::with_capacity(raw_lines.len());
        let mut current_section: Option<String> = None;
        let mut in_generated = false;

        for raw in raw_lines {
            let trimmed = raw.trim();
            if trimmed.starts_with("# >>> generated") {
                in_generated = true;
                lines.push(TkLine {
                    raw,
                    section: current_section.clone(),
                    in_generated_block: true,
                    kind: TkLineKind::BlankOrComment,
                });
                continue;
            }
            if trimmed.starts_with("# <<< generated") {
                lines.push(TkLine {
                    raw,
                    section: current_section.clone(),
                    in_generated_block: true,
                    kind: TkLineKind::BlankOrComment,
                });
                in_generated = false;
                continue;
            }
            if trimmed.is_empty() || trimmed.starts_with('#') {
                lines.push(TkLine {
                    raw,
                    section: current_section.clone(),
                    in_generated_block: in_generated,
                    kind: TkLineKind::BlankOrComment,
                });
                continue;
            }
            if let Some((name, parent)) = parse_tk_section_header(trimmed) {
                current_section = Some(name.clone());
                in_generated = false;
                lines.push(TkLine {
                    raw,
                    section: Some(name.clone()),
                    in_generated_block: false,
                    kind: TkLineKind::SectionHeader { name, parent },
                });
                continue;
            }
            if let Some(entry) = parse_tk_entry(&raw) {
                lines.push(TkLine {
                    raw,
                    section: current_section.clone(),
                    in_generated_block: in_generated,
                    kind: entry,
                });
                continue;
            }
            lines.push(TkLine {
                raw,
                section: current_section.clone(),
                in_generated_block: in_generated,
                kind: TkLineKind::BlankOrComment,
            });
        }

        Self {
            has_bom,
            eol,
            had_trailing_newline,
            lines,
        }
    }

    /// Serializes back with 100% byte-for-byte preservation on untouched lines.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.lines.len() * 48);
        if self.has_bom {
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
        }
        let eol = self.eol.as_str().as_bytes();
        for (i, line) in self.lines.iter().enumerate() {
            out.extend_from_slice(line.raw.as_bytes());
            if i + 1 < self.lines.len() || self.had_trailing_newline {
                out.extend_from_slice(eol);
            }
        }
        out
    }

    pub fn section_views(&self) -> Vec<TrueKeysSectionView> {
        let mut sections: Vec<TrueKeysSectionView> = Vec::new();
        for (idx, line) in self.lines.iter().enumerate() {
            match &line.kind {
                TkLineKind::SectionHeader { name, parent } => {
                    sections.push(TrueKeysSectionView {
                        name: name.clone(),
                        parent: parent.clone(),
                        header_line: idx,
                        entries: Vec::new(),
                    });
                }
                TkLineKind::Entry {
                    key,
                    value,
                    comment,
                    ..
                } => {
                    if let Some(sec) = sections.last_mut() {
                        let tokens: Vec<String> = value
                            .split_whitespace()
                            .map(|t| t.to_string())
                            .collect();
                        let is_synthetic_key = vk_map::lookup_by_any_name(key)
                            .is_some_and(|d| d.is_synthetic_truekeys);
                        sec.entries.push(TrueKeysSectionEntry {
                            line_index: idx,
                            key: key.clone(),
                            value: value.clone(),
                            tokens,
                            comment: comment.clone(),
                            in_generated_block: line.in_generated_block,
                            is_synthetic_key,
                        });
                    }
                }
                TkLineKind::BlankOrComment => {}
            }
        }
        sections
    }

    pub fn get_section_kv(&self, section: &str, key: &str) -> Option<String> {
        let mut found = None;
        for line in &self.lines {
            if !line
                .section
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(section))
            {
                continue;
            }
            if let TkLineKind::Entry { key: k, value, .. } = &line.kind {
                if k.eq_ignore_ascii_case(key) {
                    found = Some(value.clone());
                }
            }
        }
        found
    }

    pub fn section_kv_map(&self, section: &str) -> BTreeMap<String, String> {
        let mut map = BTreeMap::new();
        for line in &self.lines {
            if !line
                .section
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(section))
            {
                continue;
            }
            if let TkLineKind::Entry { key, value, .. } = &line.kind {
                map.insert(key.clone(), value.clone());
            }
        }
        map
    }

    pub fn set_section_kv(&mut self, section: &str, key: &str, new_value: &str) {
        let mut target_idx = None;
        for (i, line) in self.lines.iter().enumerate() {
            if line
                .section
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(section))
            {
                if let TkLineKind::Entry { key: k, .. } = &line.kind {
                    if k.eq_ignore_ascii_case(key) {
                        target_idx = Some(i);
                    }
                }
            }
        }
        if let Some(idx) = target_idx {
            let old_key = match &self.lines[idx].kind {
                TkLineKind::Entry { key: k, .. } => k.clone(),
                _ => key.to_string(),
            };
            self.rewrite_entry(idx, &old_key, new_value);
        } else {
            self.insert_entry_in_section(section, key, new_value);
        }
    }

    pub fn remove_section_kv(&mut self, section: &str, key: &str) {
        self.lines.retain(|line| {
            if !line
                .section
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(section))
            {
                return true;
            }
            match &line.kind {
                TkLineKind::Entry { key: k, .. } => !k.eq_ignore_ascii_case(key),
                _ => true,
            }
        });
    }

    fn rewrite_entry(&mut self, idx: usize, new_key: &str, new_val: &str) {
        let line = &mut self.lines[idx];
        if let TkLineKind::Entry {
            key,
            value,
            comment,
            sep_before_eq,
            sep_after_eq,
            ws_before_comment,
        } = &mut line.kind
        {
            *key = new_key.to_string();
            *value = new_val.to_string();
            let base = if new_val.is_empty() {
                format!("{new_key}{sep_before_eq}=")
            } else {
                format!("{new_key}{sep_before_eq}={sep_after_eq}{new_val}")
            };
            line.raw = match comment {
                Some(c) => {
                    let gap = if ws_before_comment.is_empty() {
                        "   "
                    } else {
                        ws_before_comment.as_str()
                    };
                    format!("{base}{gap}{c}")
                }
                None => base,
            };
        }
    }

    fn insert_entry_in_section(&mut self, section: &str, key: &str, value: &str) {
        let mut header_idx = None;
        for (i, line) in self.lines.iter().enumerate() {
            if let TkLineKind::SectionHeader { name, .. } = &line.kind {
                if name.eq_ignore_ascii_case(section) {
                    header_idx = Some(i);
                    break;
                }
            }
        }
        let raw = if value.is_empty() {
            format!("{key} =")
        } else {
            format!("{key} = {value}")
        };
        let new_line = TkLine {
            raw,
            section: Some(section.to_string()),
            in_generated_block: false,
            kind: TkLineKind::Entry {
                key: key.to_string(),
                value: value.to_string(),
                comment: None,
                sep_before_eq: " ".into(),
                sep_after_eq: " ".into(),
                ws_before_comment: String::new(),
            },
        };

        if let Some(start) = header_idx {
            let mut end = self.lines.len();
            for i in (start + 1)..self.lines.len() {
                if matches!(self.lines[i].kind, TkLineKind::SectionHeader { .. }) {
                    end = i;
                    break;
                }
            }
            // For [native], insert BEFORE `# >>> generated` so user edits stay out of generated block!
            if section.eq_ignore_ascii_case("native") {
                for i in (start + 1)..end {
                    if self.lines[i].in_generated_block {
                        end = i;
                        break;
                    }
                }
            }
            let mut insert_at = end;
            while insert_at > start + 1 && self.lines[insert_at - 1].raw.trim().is_empty() {
                insert_at -= 1;
            }
            self.lines.insert(insert_at, new_line);
        } else {
            if !self.lines.is_empty() && !self.lines.last().unwrap().raw.trim().is_empty() {
                self.lines.push(TkLine {
                    raw: String::new(),
                    section: None,
                    in_generated_block: false,
                    kind: TkLineKind::BlankOrComment,
                });
            }
            self.lines.push(TkLine {
                raw: format!("[{section}]"),
                section: Some(section.to_string()),
                in_generated_block: false,
                kind: TkLineKind::SectionHeader {
                    name: section.to_string(),
                    parent: None,
                },
            });
            self.lines.push(new_line);
        }
    }

    // ---- Descriptor Query & Mutation Helpers ----

    fn find_native_line_with_action(&self, action: &str) -> Option<(usize, String)> {
        for (i, line) in self.lines.iter().enumerate() {
            if line.in_generated_block
                || !line
                    .section
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("native"))
            {
                continue;
            }
            if let TkLineKind::Entry { key, value, .. } = &line.kind {
                if is_synthetic_key_name(key) {
                    continue;
                }
                if value.split_whitespace().any(|t| t == action) {
                    return Some((i, key.clone()));
                }
            }
        }
        None
    }

    fn find_section_line_matching<F>(&self, section: &str, pred: F) -> Option<(usize, String)>
    where
        F: Fn(&str, &str) -> bool,
    {
        for (i, line) in self.lines.iter().enumerate() {
            if !line
                .section
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(section))
            {
                continue;
            }
            if let TkLineKind::Entry { key, value, .. } = &line.kind {
                if pred(key, value) {
                    return Some((i, key.clone()));
                }
            }
        }
        None
    }

    fn find_extra_aliases_for(&self, canonical_key: &str) -> Vec<String> {
        let needle = format!("key:{canonical_key}");
        let mut out = Vec::new();
        for line in &self.lines {
            let Some(sec) = line.section.as_deref() else { continue };
            if !matches!(sec, "common" | "foot" | "menu" | "map") {
                continue;
            }
            if let TkLineKind::Entry { key, value, .. } = &line.kind {
                if value.split_whitespace().any(|t| t.eq_ignore_ascii_case(&needle)) {
                    out.push(format!("[{sec}] {key} = {value}"));
                }
            }
        }
        out
    }

    pub fn evaluate_simple_bindings(&self) -> Vec<SimpleBindingView> {
        SIMPLE_DESCRIPTORS
            .iter()
            .map(|d| self.evaluate_one_descriptor(d))
            .collect()
    }

    fn evaluate_one_descriptor(&self, desc: &ActionBindingDescriptor) -> SimpleBindingView {
        let mut key: Option<String> = None;
        let mut custom_fallback = false;
        let mut custom_reason: Option<String> = None;
        let mut linked_sections: Vec<String> = Vec::new();

        match desc.kind {
            ActionDescriptorKind::DirectNativeToken { actions } => {
                linked_sections.push("native".into());
                let found: Vec<_> = actions
                    .iter()
                    .filter_map(|a| self.find_native_line_with_action(a))
                    .collect();
                if found.is_empty() {
                    custom_fallback = true;
                    custom_reason = Some(format!(
                        "Action `{}` not found in [native] (edit in Expert Mode)",
                        actions[0]
                    ));
                } else {
                    let first_key = found[0].1.clone();
                    if found
                        .iter()
                        .all(|(_, k)| k.eq_ignore_ascii_case(&first_key))
                    {
                        key = Some(first_key);
                    } else {
                        custom_fallback = true;
                        custom_reason = Some(
                            "Split across multiple keys in [native] — Custom (edit in Expert Mode)"
                                .into(),
                        );
                    }
                }
            }
            ActionDescriptorKind::SectionKey {
                section,
                match_token,
            } => {
                linked_sections.push(section.into());
                if let Some((_, k)) = self.find_section_line_matching(section, |_, val| {
                    val.split_whitespace()
                        .any(|t| token_matches_section_spec(t, match_token))
                }) {
                    key = Some(k);
                } else {
                    custom_fallback = true;
                    custom_reason = Some(format!(
                        "Token `{match_token}` not found in [{section}] — Custom (edit in Expert Mode)"
                    ));
                }
            }
            ActionDescriptorKind::PairedNativeAndAlias { pair_id } => {
                match self.inspect_paired(pair_id) {
                    Ok((k, secs)) => {
                        key = Some(k);
                        linked_sections = secs;
                    }
                    Err(reason) => {
                        custom_fallback = true;
                        custom_reason = Some(reason);
                    }
                }
            }
            ActionDescriptorKind::MultiSectionAlias { multi_id } => {
                match self.inspect_multi(multi_id) {
                    Ok((k, secs)) => {
                        key = Some(k);
                        linked_sections = secs;
                    }
                    Err(reason) => {
                        custom_fallback = true;
                        custom_reason = Some(reason);
                    }
                }
            }
        }

        let display_label = match &key {
            Some(k) => vk_map::lookup_by_any_name(k)
                .map(|d| d.display_label.to_string())
                .unwrap_or_else(|| k.clone()),
            None => "Custom (Expert Mode)".to_string(),
        };
        let extra_aliases = key
            .as_deref()
            .map(|k| self.find_extra_aliases_for(k))
            .unwrap_or_default();

        SimpleBindingView {
            id: desc.id.to_string(),
            category: desc.category.to_string(),
            label: desc.label.to_string(),
            about: desc.about.to_string(),
            descriptor_kind: desc.descriptor_kind_name().to_string(),
            key,
            display_label,
            custom_fallback,
            custom_reason,
            linked_sections,
            extra_aliases,
        }
    }

    fn inspect_paired(&self, pair_id: &str) -> Result<(String, Vec<String>), String> {
        match pair_id {
            "focus_mode" => {
                let nat = self
                    .find_native_line_with_action("SPECIAL_ABILITY")
                    .ok_or("Missing non-F14 SPECIAL_ABILITY in [native] — Custom (edit in Expert Mode)")?;
                let com = self
                    .find_section_line_matching("common", |_, v| {
                        v.split_whitespace().any(|t| t.eq_ignore_ascii_case("key:F14"))
                    })
                    .ok_or("Missing key:F14 alias in [common] — Custom (edit in Expert Mode)")?;
                if !nat.1.eq_ignore_ascii_case(&com.1) {
                    return Err(format!(
                        "[native] ({}) and [common] ({}) diverged — Custom (edit in Expert Mode)",
                        nat.1, com.1
                    ));
                }
                Ok((nat.1, vec!["native".into(), "common".into()]))
            }
            "weapon_wheel" => {
                let nat = self
                    .find_native_line_with_action("OPEN_WHEEL_MENU")
                    .ok_or("Missing OPEN_WHEEL_MENU in [native]")?;
                let com = self
                    .find_section_line_matching("common", |_, v| {
                        v.split_whitespace().any(|t| t.eq_ignore_ascii_case("key:F13"))
                    })
                    .ok_or("Missing key:F13 alias in [common]")?;
                if !nat.1.eq_ignore_ascii_case(&com.1) {
                    return Err(format!(
                        "[native] ({}) and [common] ({}) diverged — Custom (edit in Expert Mode)",
                        nat.1, com.1
                    ));
                }
                Ok((nat.1, vec!["native".into(), "common".into(), "foot".into()]))
            }
            "holster" => {
                let wheel_key = self
                    .find_native_line_with_action("OPEN_WHEEL_MENU")
                    .map(|(_, k)| k)
                    .unwrap_or_else(|| "Tab".into());
                let needle = format!("tap:key:{wheel_key}");
                let foot = self
                    .find_section_line_matching("foot", |_, v| {
                        v.split_whitespace().any(|t| t.eq_ignore_ascii_case(&needle))
                    })
                    .ok_or("Holster line not found in [foot] — Custom (edit in Expert Mode)")?;
                Ok((foot.1, vec!["foot".into()]))
            }
            "aim" => {
                let nat = self
                    .find_native_line_with_action("AIM")
                    .ok_or("Missing AIM in [native]")?;
                let opt = self
                    .get_section_kv("options", "aim_key")
                    .ok_or("Missing aim_key in [options]")?;
                if !nat.1.eq_ignore_ascii_case(&opt) {
                    return Err(format!(
                        "[native] AIM ({}) and [options] aim_key ({}) diverged — Custom (edit in Expert Mode)",
                        nat.1, opt
                    ));
                }
                Ok((nat.1, vec!["native".into(), "options".into()]))
            }
            "reload_melee" => {
                let nat = self
                    .find_native_line_with_action("RELOAD")
                    .ok_or("Missing RELOAD in [native]")?;
                let foot = self
                    .find_section_line_matching("foot", |_, v| {
                        v.split_whitespace().any(|t| t.eq_ignore_ascii_case("key:F23"))
                    })
                    .ok_or("Missing key:F23 alias in [foot]")?;
                if !nat.1.eq_ignore_ascii_case(&foot.1) {
                    return Err(format!(
                        "[native] RELOAD ({}) and [foot] key:F23 ({}) diverged — Custom (edit in Expert Mode)",
                        nat.1, foot.1
                    ));
                }
                Ok((nat.1, vec!["native".into(), "foot".into()]))
            }
            "veh_throttle" => {
                let veh = self
                    .find_section_line_matching("vehicle", |_, v| {
                        v.split_whitespace()
                            .any(|t| t.starts_with("VEH_ACCELERATE"))
                    })
                    .ok_or("Missing VEH_ACCELERATE in [vehicle]")?;
                let nat = self
                    .find_native_line_with_action("VEH_BOAT_ACCELERATE")
                    .ok_or("Missing VEH_BOAT_ACCELERATE in [native]")?;
                let bike = self.find_section_line_matching("bicycle", |_, v| {
                    v.split_whitespace().any(|t| t == "VEH_PUSHBIKE_PEDAL")
                });
                if !veh.1.eq_ignore_ascii_case(&nat.1)
                    || bike
                        .as_ref()
                        .is_some_and(|(_, bk)| !bk.eq_ignore_ascii_case(&veh.1))
                {
                    return Err(
                        "Vehicle throttle keys diverged across [vehicle]/[native]/[bicycle] — Custom (edit in Expert Mode)"
                            .into(),
                    );
                }
                Ok((
                    veh.1,
                    vec!["vehicle".into(), "native".into(), "bicycle".into()],
                ))
            }
            "veh_brake" => {
                let nat = self
                    .find_native_line_with_action("VEH_BRAKE")
                    .ok_or("Missing VEH_BRAKE in [native]")?;
                let veh = self.find_section_line_matching("vehicle", |_, v| {
                    v.split_whitespace().any(|t| t == "LOCKPICK_LEFT_UD")
                });
                if veh
                    .as_ref()
                    .is_some_and(|(_, vk)| !vk.eq_ignore_ascii_case(&nat.1))
                {
                    return Err(
                        "Vehicle brake keys diverged across [native] and [vehicle] — Custom (edit in Expert Mode)"
                            .into(),
                    );
                }
                Ok((nat.1, vec!["native".into(), "vehicle".into()]))
            }
            "veh_nitro" => {
                let nat = self
                    .find_native_line_with_action("VEH_CAR_BOOST")
                    .ok_or("Missing VEH_CAR_BOOST in [native]")?;
                let veh = self.find_section_line_matching("vehicle", |_, v| {
                    v.split_whitespace().any(|t| t == "VEH_CAR_BOOST")
                });
                if veh
                    .as_ref()
                    .is_some_and(|(_, vk)| !vk.eq_ignore_ascii_case(&nat.1))
                {
                    return Err(
                        "Vehicle Nitro keys diverged across [native] and [vehicle] — Custom (edit in Expert Mode)"
                            .into(),
                    );
                }
                Ok((nat.1, vec!["native".into(), "vehicle".into()]))
            }
            "veh_horn" => {
                let nat = self
                    .find_native_line_with_action("VEH_HORN")
                    .ok_or("Missing VEH_HORN in [native]")?;
                let veh = self.find_section_line_matching("vehicle", |_, v| {
                    let toks: Vec<&str> = v.split_whitespace().collect();
                    toks == ["VEH_HORN"]
                });
                if veh
                    .as_ref()
                    .is_some_and(|(_, vk)| !vk.eq_ignore_ascii_case(&nat.1))
                {
                    return Err(
                        "Vehicle Horn keys diverged across [native] and [vehicle] — Custom (edit in Expert Mode)"
                            .into(),
                    );
                }
                Ok((nat.1, vec!["native".into(), "vehicle".into()]))
            }
            "veh_headlights" => {
                let nat = self
                    .find_native_line_with_action("VEH_HEADLIGHT_NEXT")
                    .ok_or("Missing VEH_HEADLIGHT_NEXT in [native]")?;
                let veh = self.find_section_line_matching("vehicle", |_, v| {
                    v.split_whitespace().any(|t| t == "INTERACT_LOCKON_NEG")
                });
                if veh
                    .as_ref()
                    .is_some_and(|(_, vk)| !vk.eq_ignore_ascii_case(&nat.1))
                {
                    return Err(
                        "Vehicle Headlights diverged across [native] and [vehicle] — Custom (edit in Expert Mode)"
                            .into(),
                    );
                }
                Ok((nat.1, vec!["native".into(), "vehicle".into()]))
            }
            _ => Err(format!("Unknown paired descriptor `{pair_id}`")),
        }
    }

    fn inspect_multi(&self, multi_id: &str) -> Result<(String, Vec<String>), String> {
        match multi_id {
            "interact_f21_f22" => {
                let com = self
                    .find_section_line_matching("common", |_, v| {
                        v.split_whitespace().any(|t| t.eq_ignore_ascii_case("key:F22"))
                    })
                    .ok_or("Missing key:F22 in [common]")?;
                let foot = self
                    .find_section_line_matching("foot", |_, v| {
                        v.contains("key:F21") && v.contains("key:F22")
                    })
                    .ok_or("Missing F21/F22 split line in [foot]")?;
                let veh = self.find_section_line_matching("vehicle", |_, v| {
                    v.contains("key:F22") && v.contains("layer:talk")
                });
                let heli = self.find_section_line_matching("heli", |_, v| v.contains("key:F22"));
                let plane = self.find_section_line_matching("plane", |_, v| v.contains("key:F22"));
                let nat_veh = self.find_native_line_with_action("INTERACT_LOCKON_VEH");

                let k = &com.1;
                let all_match = foot.1.eq_ignore_ascii_case(k)
                    && veh.as_ref().is_none_or(|(_, x)| x.eq_ignore_ascii_case(k))
                    && heli.as_ref().is_none_or(|(_, x)| x.eq_ignore_ascii_case(k))
                    && plane.as_ref().is_none_or(|(_, x)| x.eq_ignore_ascii_case(k))
                    && nat_veh
                        .as_ref()
                        .is_none_or(|(_, x)| x.eq_ignore_ascii_case(k));
                if !all_match {
                    return Err(
                        "Interact (F21/F22) keys diverged across sections — Custom (edit in Expert Mode)"
                            .into(),
                    );
                }
                Ok((
                    k.clone(),
                    vec![
                        "common".into(),
                        "foot".into(),
                        "vehicle".into(),
                        "heli".into(),
                        "plane".into(),
                        "native".into(),
                    ],
                ))
            }
            "veh_steer_left" | "veh_steer_right" => {
                let (v_tok, b_tok) = if multi_id == "veh_steer_left" {
                    ("@STEER_LEFT", "VEH_BOAT_TURN_LR*-1")
                } else {
                    ("@STEER_RIGHT", "VEH_BOAT_TURN_LR")
                };
                let veh = self
                    .find_section_line_matching("vehicle", |_, v| {
                        v.split_whitespace().any(|t| t == v_tok)
                    })
                    .ok_or("Missing steer binding in [vehicle]")?;
                let boat = self.find_section_line_matching("boat", |_, v| {
                    v.split_whitespace().any(|t| t == b_tok)
                });
                if boat
                    .as_ref()
                    .is_some_and(|(_, bk)| !bk.eq_ignore_ascii_case(&veh.1))
                {
                    return Err(
                        "Steering keys diverged across [vehicle] and [boat] — Custom (edit in Expert Mode)"
                            .into(),
                    );
                }
                Ok((veh.1, vec!["vehicle".into(), "boat".into()]))
            }
            "air_pitch_down" | "air_pitch_up" | "air_roll_left" | "air_roll_right" => {
                let tok = match multi_id {
                    "air_pitch_down" => "@PITCH_DOWN",
                    "air_pitch_up" => "@PITCH_UP",
                    "air_roll_left" => "@ROLL_LEFT",
                    _ => "@ROLL_RIGHT",
                };
                let heli = self
                    .find_section_line_matching("heli", |_, v| {
                        v.split_whitespace().any(|t| t == tok)
                    })
                    .ok_or("Missing aircraft binding in [heli]")?;
                let plane = self.find_section_line_matching("plane", |_, v| {
                    v.split_whitespace().any(|t| t == tok)
                });
                if plane
                    .as_ref()
                    .is_some_and(|(_, pk)| !pk.eq_ignore_ascii_case(&heli.1))
                {
                    return Err(
                        "Aircraft pitch/roll keys diverged across [heli] and [plane] — Custom (edit in Expert Mode)"
                            .into(),
                    );
                }
                Ok((heli.1, vec!["heli".into(), "plane".into()]))
            }
            _ => Err(format!("Unknown multi-section descriptor `{multi_id}`")),
        }
    }

    /// Atomically applies a Simple-Mode rebind via its typed `ActionBindingDescriptor`.
    /// Never mutates `F13..F23` plumbing lines or `# >>> generated` block!
    pub fn apply_simple_rebind(&mut self, action_id: &str, raw_new_key: &str) -> ApiResult<()> {
        let desc = SIMPLE_DESCRIPTORS
            .iter()
            .find(|d| d.id == action_id)
            .ok_or_else(|| {
                ApiError::validation(format!("Unknown TrueKeys simple action `{action_id}`"))
            })?;

        let new_def = vk_map::lookup_by_any_name(raw_new_key).ok_or_else(|| {
            ApiError::validation(format!("Unrecognized key `{raw_new_key}` for TrueKeys"))
        })?;
        if new_def.is_synthetic_truekeys {
            return Err(ApiError::validation(format!(
                "Synthetic key `{}` is reserved for TrueKeys internal plumbing and cannot be bound as a user key",
                new_def.truekeys_name
            )));
        }
        let new_key = new_def.truekeys_name;

        let current_view = self.evaluate_one_descriptor(desc);
        if current_view.custom_fallback {
            return Err(ApiError::conflict(
                current_view.custom_reason.unwrap_or_else(|| {
                    "Action has been customized — edit in Expert Mode".to_string()
                }),
            ));
        }

        match desc.kind {
            ActionDescriptorKind::DirectNativeToken { actions } => {
                self.move_native_tokens(actions, new_key)?;
            }
            ActionDescriptorKind::SectionKey {
                section,
                match_token,
            } => {
                let (idx, _) = self
                    .find_section_line_matching(section, |_, v| {
                        v.split_whitespace()
                            .any(|t| token_matches_section_spec(t, match_token))
                    })
                    .ok_or_else(|| {
                        ApiError::not_found(format!(
                            "Could not find `{match_token}` in [{section}]"
                        ))
                    })?;
                let val = self.entry_value(idx).unwrap_or_default();
                self.rewrite_entry(idx, new_key, &val);
            }
            ActionDescriptorKind::PairedNativeAndAlias { pair_id } => {
                self.apply_paired_rebind(pair_id, new_key)?;
            }
            ActionDescriptorKind::MultiSectionAlias { multi_id } => {
                self.apply_multi_rebind(multi_id, new_key)?;
            }
        }
        Ok(())
    }

    fn move_native_tokens(&mut self, actions: &[&str], new_key: &str) -> ApiResult<()> {
        let Some((idx, old_key)) = self.find_native_line_with_action(actions[0]) else {
            return Err(ApiError::not_found(format!(
                "Action `{}` not found in [native]",
                actions[0]
            )));
        };
        if old_key.eq_ignore_ascii_case(new_key) {
            return Ok(());
        }
        let existing_val = self.entry_value(idx).unwrap_or_default();
        let existing_tokens: Vec<&str> = existing_val.split_whitespace().collect();
        let remaining: Vec<&str> = existing_tokens
            .iter()
            .copied()
            .filter(|t| !actions.contains(t))
            .collect();

        if remaining.is_empty() {
            // Whole line belongs to this action group -> rename LHS cleanly in-place!
            self.rewrite_entry(idx, new_key, &existing_val);
        } else {
            // Split: keep unrelated tokens on old_key, insert new line right after for moved tokens.
            let moved: Vec<&str> = existing_tokens
                .iter()
                .copied()
                .filter(|t| actions.contains(t))
                .collect();
            let rem_str = remaining.join(" ");
            let moved_str = moved.join(" ");
            self.rewrite_entry(idx, &old_key, &rem_str);
            let new_line = TkLine {
                raw: format!("{new_key} = {moved_str}"),
                section: Some("native".to_string()),
                in_generated_block: false,
                kind: TkLineKind::Entry {
                    key: new_key.to_string(),
                    value: moved_str,
                    comment: None,
                    sep_before_eq: " ".into(),
                    sep_after_eq: " ".into(),
                    ws_before_comment: String::new(),
                },
            };
            self.lines.insert(idx + 1, new_line);
        }
        Ok(())
    }

    fn apply_paired_rebind(&mut self, pair_id: &str, new_key: &str) -> ApiResult<()> {
        match pair_id {
            "focus_mode" => {
                let (nat_idx, _) = self
                    .find_native_line_with_action("SPECIAL_ABILITY")
                    .ok_or_else(|| ApiError::not_found("SPECIAL_ABILITY missing in [native]"))?;
                let (com_idx, _) = self
                    .find_section_line_matching("common", |_, v| {
                        v.split_whitespace().any(|t| t.eq_ignore_ascii_case("key:F14"))
                    })
                    .ok_or_else(|| ApiError::not_found("key:F14 missing in [common]"))?;
                let nat_val = self.entry_value(nat_idx).unwrap_or_default();
                let com_val = self.entry_value(com_idx).unwrap_or_default();
                self.rewrite_entry(nat_idx, new_key, &nat_val);
                self.rewrite_entry(com_idx, new_key, &com_val);
            }
            "weapon_wheel" => {
                let (nat_idx, old_key) = self
                    .find_native_line_with_action("OPEN_WHEEL_MENU")
                    .ok_or_else(|| ApiError::not_found("OPEN_WHEEL_MENU missing in [native]"))?;
                let (com_idx, _) = self
                    .find_section_line_matching("common", |_, v| {
                        v.split_whitespace().any(|t| t.eq_ignore_ascii_case("key:F13"))
                    })
                    .ok_or_else(|| ApiError::not_found("key:F13 missing in [common]"))?;
                let nat_val = self.entry_value(nat_idx).unwrap_or_default();
                let com_val = self.entry_value(com_idx).unwrap_or_default();
                self.rewrite_entry(nat_idx, new_key, &nat_val);
                self.rewrite_entry(com_idx, new_key, &com_val);

                // Keep [foot] holster `tap:key:<OldWheel>` in sync!
                let old_holster_tok = format!("tap:key:{old_key}");
                let new_holster_tok = format!("tap:key:{new_key}");
                if let Some((h_idx, h_key)) = self.find_section_line_matching("foot", |_, v| {
                    v.split_whitespace()
                        .any(|t| t.eq_ignore_ascii_case(&old_holster_tok))
                }) {
                    let h_val = self.entry_value(h_idx).unwrap_or_default();
                    let replaced: Vec<String> = h_val
                        .split_whitespace()
                        .map(|t| {
                            if t.eq_ignore_ascii_case(&old_holster_tok) {
                                new_holster_tok.clone()
                            } else {
                                t.to_string()
                            }
                        })
                        .collect();
                    self.rewrite_entry(h_idx, &h_key, &replaced.join(" "));
                }
            }
            "holster" => {
                let wheel_key = self
                    .find_native_line_with_action("OPEN_WHEEL_MENU")
                    .map(|(_, k)| k)
                    .unwrap_or_else(|| "Tab".into());
                let needle = format!("tap:key:{wheel_key}");
                let (h_idx, _) = self
                    .find_section_line_matching("foot", |_, v| {
                        v.split_whitespace().any(|t| t.eq_ignore_ascii_case(&needle))
                    })
                    .ok_or_else(|| ApiError::not_found("Holster line missing in [foot]"))?;
                let h_val = self.entry_value(h_idx).unwrap_or_default();
                self.rewrite_entry(h_idx, new_key, &h_val);
            }
            "aim" => {
                self.move_native_tokens(&["AIM", "INTERACT_LOCKON", "MELEE_STRAFE"], new_key)?;
                self.set_section_kv("options", "aim_key", new_key);
            }
            "reload_melee" => {
                let (nat_idx, _) = self
                    .find_native_line_with_action("RELOAD")
                    .ok_or_else(|| ApiError::not_found("RELOAD missing in [native]"))?;
                let (foot_idx, _) = self
                    .find_section_line_matching("foot", |_, v| {
                        v.split_whitespace().any(|t| t.eq_ignore_ascii_case("key:F23"))
                    })
                    .ok_or_else(|| ApiError::not_found("key:F23 missing in [foot]"))?;
                let nat_val = self.entry_value(nat_idx).unwrap_or_default();
                let foot_val = self.entry_value(foot_idx).unwrap_or_default();
                self.rewrite_entry(nat_idx, new_key, &nat_val);
                self.rewrite_entry(foot_idx, new_key, &foot_val);
            }
            "veh_throttle" => {
                let (veh_idx, _) = self
                    .find_section_line_matching("vehicle", |_, v| {
                        v.split_whitespace()
                            .any(|t| t.starts_with("VEH_ACCELERATE"))
                    })
                    .ok_or_else(|| ApiError::not_found("VEH_ACCELERATE missing in [vehicle]"))?;
                let (nat_idx, _) = self
                    .find_native_line_with_action("VEH_BOAT_ACCELERATE")
                    .ok_or_else(|| ApiError::not_found("VEH_BOAT_ACCELERATE missing in [native]"))?;
                let veh_val = self.entry_value(veh_idx).unwrap_or_default();
                let nat_val = self.entry_value(nat_idx).unwrap_or_default();
                self.rewrite_entry(veh_idx, new_key, &veh_val);
                self.rewrite_entry(nat_idx, new_key, &nat_val);
                if let Some((bike_idx, _)) = self.find_section_line_matching("bicycle", |_, v| {
                    v.split_whitespace().any(|t| t == "VEH_PUSHBIKE_PEDAL")
                }) {
                    let b_val = self.entry_value(bike_idx).unwrap_or_default();
                    self.rewrite_entry(bike_idx, new_key, &b_val);
                }
            }
            "veh_brake" => {
                let (nat_idx, _) = self
                    .find_native_line_with_action("VEH_BRAKE")
                    .ok_or_else(|| ApiError::not_found("VEH_BRAKE missing in [native]"))?;
                let nat_val = self.entry_value(nat_idx).unwrap_or_default();
                self.rewrite_entry(nat_idx, new_key, &nat_val);
                if let Some((veh_idx, _)) = self.find_section_line_matching("vehicle", |_, v| {
                    v.split_whitespace().any(|t| t == "LOCKPICK_LEFT_UD")
                }) {
                    let v_val = self.entry_value(veh_idx).unwrap_or_default();
                    self.rewrite_entry(veh_idx, new_key, &v_val);
                }
            }
            "veh_nitro" => {
                self.move_native_tokens(&["VEH_CAR_BOOST"], new_key)?;
                if let Some((veh_idx, _)) = self.find_section_line_matching("vehicle", |_, v| {
                    v.split_whitespace().any(|t| t == "VEH_CAR_BOOST")
                }) {
                    let v_val = self.entry_value(veh_idx).unwrap_or_default();
                    self.rewrite_entry(veh_idx, new_key, &v_val);
                }
            }
            "veh_horn" => {
                self.move_native_tokens(&["VEH_HORN"], new_key)?;
                if let Some((veh_idx, _)) = self.find_section_line_matching("vehicle", |_, v| {
                    let toks: Vec<&str> = v.split_whitespace().collect();
                    toks == ["VEH_HORN"]
                }) {
                    let v_val = self.entry_value(veh_idx).unwrap_or_default();
                    self.rewrite_entry(veh_idx, new_key, &v_val);
                }
            }
            "veh_headlights" => {
                let (nat_idx, old_key) = self
                    .find_native_line_with_action("VEH_HEADLIGHT_NEXT")
                    .ok_or_else(|| ApiError::not_found("VEH_HEADLIGHT_NEXT missing in [native]"))?;
                let nat_val = self.entry_value(nat_idx).unwrap_or_default();
                self.rewrite_entry(nat_idx, new_key, &nat_val);
                if let Some((veh_idx, _)) = self.find_section_line_matching("vehicle", |_, v| {
                    v.split_whitespace().any(|t| t == "INTERACT_LOCKON_NEG")
                }) {
                    let old_ref = format!("key:{old_key}");
                    let new_ref = format!("key:{new_key}");
                    let v_val = self.entry_value(veh_idx).unwrap_or_default();
                    let updated: Vec<String> = v_val
                        .split_whitespace()
                        .map(|t| {
                            if t.eq_ignore_ascii_case(&old_ref) {
                                new_ref.clone()
                            } else {
                                t.to_string()
                            }
                        })
                        .collect();
                    self.rewrite_entry(veh_idx, new_key, &updated.join(" "));
                }
            }
            other => return Err(ApiError::validation(format!("Unknown pair `{other}`"))),
        }
        Ok(())
    }

    fn apply_multi_rebind(&mut self, multi_id: &str, new_key: &str) -> ApiResult<()> {
        match multi_id {
            "interact_f21_f22" => {
                let targets: Vec<Option<usize>> = vec![
                    self.find_section_line_matching("common", |_, v| {
                        v.split_whitespace().any(|t| t.eq_ignore_ascii_case("key:F22"))
                    })
                    .map(|(i, _)| i),
                    self.find_section_line_matching("foot", |_, v| {
                        v.contains("key:F21") && v.contains("key:F22")
                    })
                    .map(|(i, _)| i),
                    self.find_section_line_matching("vehicle", |_, v| {
                        v.contains("key:F22") && v.contains("layer:talk")
                    })
                    .map(|(i, _)| i),
                    self.find_section_line_matching("heli", |_, v| v.contains("key:F22"))
                        .map(|(i, _)| i),
                    self.find_section_line_matching("plane", |_, v| v.contains("key:F22"))
                        .map(|(i, _)| i),
                    self.find_native_line_with_action("INTERACT_LOCKON_VEH")
                        .map(|(i, _)| i),
                ];
                for idx in targets.into_iter().flatten() {
                    let val = self.entry_value(idx).unwrap_or_default();
                    self.rewrite_entry(idx, new_key, &val);
                }
            }
            "veh_steer_left" | "veh_steer_right" => {
                let (v_tok, b_tok) = if multi_id == "veh_steer_left" {
                    ("@STEER_LEFT", "VEH_BOAT_TURN_LR*-1")
                } else {
                    ("@STEER_RIGHT", "VEH_BOAT_TURN_LR")
                };
                if let Some((idx, _)) = self.find_section_line_matching("vehicle", |_, v| {
                    v.split_whitespace().any(|t| t == v_tok)
                }) {
                    let val = self.entry_value(idx).unwrap_or_default();
                    self.rewrite_entry(idx, new_key, &val);
                }
                if let Some((idx, _)) = self.find_section_line_matching("boat", |_, v| {
                    v.split_whitespace().any(|t| t == b_tok)
                }) {
                    let val = self.entry_value(idx).unwrap_or_default();
                    self.rewrite_entry(idx, new_key, &val);
                }
            }
            "air_pitch_down" | "air_pitch_up" | "air_roll_left" | "air_roll_right" => {
                let tok = match multi_id {
                    "air_pitch_down" => "@PITCH_DOWN",
                    "air_pitch_up" => "@PITCH_UP",
                    "air_roll_left" => "@ROLL_LEFT",
                    _ => "@ROLL_RIGHT",
                };
                for sec in ["heli", "plane"] {
                    if let Some((idx, _)) = self.find_section_line_matching(sec, |_, v| {
                        v.split_whitespace().any(|t| t == tok)
                    }) {
                        let val = self.entry_value(idx).unwrap_or_default();
                        self.rewrite_entry(idx, new_key, &val);
                    }
                }
            }
            other => return Err(ApiError::validation(format!("Unknown multi `{other}`"))),
        }
        Ok(())
    }

    pub fn apply_expert_op(&mut self, op: &ExpertOp) -> ApiResult<()> {
        match op {
            ExpertOp::UpdateLine {
                line_index,
                key,
                value,
                force_synthetic,
                force_generated,
            } => {
                let idx = *line_index;
                if idx >= self.lines.len() {
                    return Err(ApiError::validation(format!(
                        "Line index {idx} out of bounds"
                    )));
                }
                if self.lines[idx].in_generated_block && !force_generated && !force_synthetic {
                    return Err(ApiError::conflict(format!(
                        "Line {idx} is inside the protected `# >>> generated` block. Add a custom line above `# >>> generated` or pass `force_generated: true`."
                    )));
                }
                let old_key = match &self.lines[idx].kind {
                    TkLineKind::Entry { key: k, .. } => k.clone(),
                    _ => {
                        return Err(ApiError::validation(format!(
                            "Line {idx} is not a key = value entry"
                        )));
                    }
                };
                if !force_synthetic
                    && is_synthetic_key_name(&old_key)
                    && !old_key.eq_ignore_ascii_case(key.trim())
                {
                    return Err(ApiError::conflict(format!(
                        "Line {idx} defines TrueKeys synthetic plumbing key `{old_key}`. Pass `force_synthetic: true` only if you intend to alter F13–F23 plumbing."
                    )));
                }
                self.rewrite_entry(idx, key.trim(), value.trim());
            }
            ExpertOp::AddLine {
                section,
                key,
                value,
            } => {
                let k = key.trim();
                if k.is_empty() {
                    return Err(ApiError::validation("Key cannot be empty"));
                }
                self.insert_entry_in_section(section.trim(), k, value.trim());
            }
            ExpertOp::DeleteLine {
                line_index,
                force_synthetic,
                force_generated,
            } => {
                let idx = *line_index;
                if idx >= self.lines.len() {
                    return Err(ApiError::validation(format!(
                        "Line index {idx} out of bounds"
                    )));
                }
                if self.lines[idx].in_generated_block && !force_generated && !force_synthetic {
                    return Err(ApiError::conflict(format!(
                        "Refusing to delete line {idx} inside the protected `# >>> generated` block without `force_generated: true`"
                    )));
                }
                match &self.lines[idx].kind {
                    TkLineKind::Entry { key, .. } => {
                        if !force_synthetic && is_synthetic_key_name(key) {
                            return Err(ApiError::conflict(format!(
                                "Refusing to delete TrueKeys synthetic plumbing key `{key}` without `force_synthetic: true`"
                            )));
                        }
                    }
                    _ => {
                        return Err(ApiError::validation(format!(
                            "Line {idx} is not a deletable entry"
                        )));
                    }
                }
                self.lines.remove(idx);
            }
        }
        Ok(())
    }

    fn entry_value(&self, idx: usize) -> Option<String> {
        match &self.lines.get(idx)?.kind {
            TkLineKind::Entry { value, .. } => Some(value.clone()),
            _ => None,
        }
    }
}

fn is_synthetic_key_name(key: &str) -> bool {
    vk_map::lookup_by_any_name(key).is_some_and(|d| d.is_synthetic_truekeys)
}

fn token_matches_section_spec(tok: &str, match_token: &str) -> bool {
    if tok == match_token {
        return true;
    }
    if !match_token.contains(':') {
        if let Some((_, rhs)) = tok.rsplit_once(':') {
            return rhs == match_token;
        }
    }
    false
}

fn parse_tk_section_header(trimmed: &str) -> Option<(String, Option<String>)> {
    if !trimmed.starts_with('[') {
        return None;
    }
    let close = trimmed.find(']')?;
    let after = trimmed[close + 1..].trim();
    if !after.is_empty() && !after.starts_with('#') {
        return None;
    }
    let inside = trimmed[1..close].trim();
    if inside.is_empty() {
        return None;
    }
    if let Some((name, parent)) = inside.split_once(':') {
        Some((name.trim().to_string(), Some(parent.trim().to_string())))
    } else {
        Some((inside.to_string(), None))
    }
}

fn parse_tk_entry(raw: &str) -> Option<TkLineKind> {
    let trimmed = raw.trim_start();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
        return None;
    }
    let eq = raw.find('=')?;
    let lhs = &raw[..eq];
    let key = lhs.trim();
    if key.is_empty() {
        return None;
    }
    let sep_before_eq = &lhs[lhs.trim_end().len()..];
    let rhs = &raw[eq + 1..];
    let comment_rel = find_hash_comment(rhs);
    let (val_part, comment) = match comment_rel {
        Some(pos) => (&rhs[..pos], Some(rhs[pos..].to_string())),
        None => (rhs, None),
    };
    let leading_ws_len = val_part
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count();
    let sep_after_eq = if leading_ws_len == 0 && !val_part.trim().is_empty() {
        ""
    } else if leading_ws_len == 0 {
        " "
    } else {
        &val_part[..leading_ws_len]
    };
    let after_lead = &val_part[leading_ws_len..];
    let val_trimmed = after_lead.trim_end();
    let ws_before_comment = &after_lead[val_trimmed.len()..];

    Some(TkLineKind::Entry {
        key: key.to_string(),
        value: val_trimmed.to_string(),
        comment,
        sep_before_eq: sep_before_eq.to_string(),
        sep_after_eq: sep_after_eq.to_string(),
        ws_before_comment: ws_before_comment.to_string(),
    })
}

fn find_hash_comment(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return Some(i);
        }
    }
    None
}

// ============================================================================
// Validation & High-Level Read/Write Entrypoints
// ============================================================================

pub fn validate_truekeys_setting(section: &str, key: &str, raw: &str) -> ApiResult<String> {
    let trimmed = raw.trim();
    // Allow dynamic `kind.<N>` in `[options]`
    if section == "options" && key.starts_with("kind.") {
        let valid = ["car", "plane", "heli", "motorbike", "bicycle", "boat", "vehicle", "passenger"];
        if !valid.iter().any(|v| v.eq_ignore_ascii_case(trimmed)) {
            return Err(ApiError::validation(format!(
                "`{key}` must be a valid vehicle section name (got `{trimmed}`)"
            )));
        }
        return Ok(trimmed.to_ascii_lowercase());
    }
    let table = if section == "mouse" {
        TRUEKEYS_MOUSE_META
    } else {
        TRUEKEYS_OPTIONS_META
    };
    let Some(meta) = table.iter().find(|m| m.key.eq_ignore_ascii_case(key)) else {
        // Allow unknown/debug options (e.g., `write_actions`) without breaking power users
        return Ok(trimmed.to_string());
    };
    match meta.kind {
        "bool_tf" => match trimmed.to_ascii_lowercase().as_str() {
            "true" | "1" | "on" | "yes" => Ok("true".into()),
            "false" | "0" | "off" | "no" => Ok("false".into()),
            _ => Err(ApiError::validation(format!(
                "`[{section}] {key}` must be true or false (got `{trimmed}`)"
            ))),
        },
        "bool_onoff" => match trimmed.to_ascii_lowercase().as_str() {
            "on" | "1" | "true" | "yes" => Ok("on".into()),
            "off" | "0" | "false" | "no" => Ok("off".into()),
            _ => Err(ApiError::validation(format!(
                "`[{section}] {key}` must be on or off (got `{trimmed}`)"
            ))),
        },
        "enum" => {
            let found = meta
                .choices
                .iter()
                .copied()
                .find(|c| c.eq_ignore_ascii_case(trimmed))
                .ok_or_else(|| {
                    ApiError::validation(format!(
                        "`[{section}] {key}` must be one of [{}] (got `{trimmed}`)",
                        meta.choices.join(", ")
                    ))
                })?;
            Ok(found.to_string())
        }
        "float" => {
            if trimmed.is_empty() && meta.default_value.is_empty() {
                return Ok(String::new());
            }
            let v: f64 = trimmed.parse().map_err(|_| {
                ApiError::validation(format!("`[{section}] {key}` expects a number (got `{trimmed}`)"))
            })?;
            if !v.is_finite() {
                return Err(ApiError::validation(format!("`[{section}] {key}` must be finite")));
            }
            if let Some(min) = meta.min {
                if v < min {
                    return Err(ApiError::validation(format!(
                        "`[{section}] {key}` must be >= {min} (got {v})"
                    )));
                }
            }
            if let Some(max) = meta.max {
                if v > max {
                    return Err(ApiError::validation(format!(
                        "`[{section}] {key}` must be <= {max} (got {v})"
                    )));
                }
            }
            Ok(trimmed.to_string())
        }
        "int" => {
            if trimmed.is_empty() && meta.default_value.is_empty() {
                return Ok(String::new());
            }
            let v: i64 = trimmed.parse().map_err(|_| {
                ApiError::validation(format!(
                    "`[{section}] {key}` expects an integer (got `{trimmed}`)"
                ))
            })?;
            if let Some(min) = meta.min {
                if (v as f64) < min {
                    return Err(ApiError::validation(format!(
                        "`[{section}] {key}` must be >= {} (got {v})",
                        min as i64
                    )));
                }
            }
            if let Some(max) = meta.max {
                if (v as f64) > max {
                    return Err(ApiError::validation(format!(
                        "`[{section}] {key}` must be <= {} (got {v})",
                        max as i64
                    )));
                }
            }
            Ok(v.to_string())
        }
        "key" => {
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
                if meta.key == "pressure_key" {
                    return Ok(String::new());
                }
                return Err(ApiError::validation(format!(
                    "`[{section}] {key}` cannot be empty"
                )));
            }
            let def = vk_map::lookup_by_any_name(trimmed).ok_or_else(|| {
                ApiError::validation(format!("Unknown TrueKeys key `{trimmed}` for `{key}`"))
            })?;
            if def.is_synthetic_truekeys {
                return Err(ApiError::validation(format!(
                    "Synthetic key `{}` cannot be assigned to `{key}`",
                    def.truekeys_name
                )));
            }
            Ok(def.truekeys_name.to_string())
        }
        _ => Ok(trimmed.to_string()),
    }
}

pub fn read_truekeys_status(path: &Path) -> TrueKeysStatus {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return TrueKeysStatus {
            exists: false,
            version: None,
            loads: None,
            problems: 0,
            problem_lines: Vec::new(),
            raw: String::new(),
        };
    };
    let mut version = None;
    let mut loads = None;
    let mut problems = 0u64;
    let mut problem_lines = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some(v) = t.strip_prefix("version ") {
            version = Some(v.trim().to_string());
        } else if let Some(v) = t.strip_prefix("loads ") {
            loads = v.trim().parse::<u64>().ok();
        } else if let Some(v) = t.strip_prefix("problems ") {
            problems = v.trim().parse::<u64>().unwrap_or(0);
        } else {
            problem_lines.push(t.to_string());
        }
    }
    TrueKeysStatus {
        exists: true,
        version,
        loads,
        problems,
        problem_lines,
        raw,
    }
}

/// Parses `bin/truekeys-names-1.txt` (`0x05f  INPUT_ACCURATE_AIM  0x406adfae  mapped  x8`)
/// for Expert Mode action autocomplete.
pub fn read_truekeys_names(path: &Path) -> Vec<TrueKeysActionName> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("0x") {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(id_hex) = parts.next() else { continue };
        let Some(full_name) = parts.next() else { continue };
        let Some(action) = full_name.strip_prefix("INPUT_") else { continue };
        let rest = parts.collect::<Vec<_>>().join(" ");
        let mapped = rest.contains("mapped") && !rest.contains("no mapping");
        out.push(TrueKeysActionName {
            id_hex: id_hex.to_string(),
            action: action.to_string(),
            full_name: full_name.to_string(),
            mapped,
        });
    }
    out
}

/// Counts valid action entries in `bin/truekeys-names-1.txt` without allocating 1,232+ structs.
pub fn count_truekeys_names(path: &Path) -> usize {
    let Ok(text) = std::fs::read_to_string(path) else {
        return 0;
    };
    text.lines()
        .filter(|line| {
            let trimmed = line.trim();
            if !trimmed.starts_with("0x") {
                return false;
            }
            let mut parts = trimmed.split_whitespace();
            let Some(_) = parts.next() else { return false };
            let Some(full_name) = parts.next() else { return false };
            full_name.starts_with("INPUT_")
        })
        .count()
}

pub fn read_truekeys_state(paths: &LauncherPaths) -> (Option<TrueKeysDoc>, Value) {
    read_truekeys_state_with_options(paths, true)
}

pub fn read_truekeys_state_with_options(
    paths: &LauncherPaths,
    include_action_names: bool,
) -> (Option<TrueKeysDoc>, Value) {
    let path = paths.bin_truekeys_ini();
    let status = read_truekeys_status(&paths.bin_truekeys_status());
    let (action_names_count, action_names) = if include_action_names {
        let list = read_truekeys_names(&paths.bin_truekeys_names());
        (list.len(), list)
    } else {
        (count_truekeys_names(&paths.bin_truekeys_names()), Vec::new())
    };

    let Ok(bytes) = std::fs::read(&path) else {
        return (
            None,
            json!({
                "exists": false,
                "path": paths.rel_to_root(&path),
                "status": status,
                "options": {},
                "mouse": {},
                "options_meta": TRUEKEYS_OPTIONS_META,
                "mouse_meta": TRUEKEYS_MOUSE_META,
                "simple_bindings": [],
                "sections": [],
                "action_names_count": action_names_count,
                "action_names": action_names,
            }),
        );
    };

    let doc = TrueKeysDoc::parse(&bytes);
    let options = doc.section_kv_map("options");
    let mouse = doc.section_kv_map("mouse");
    let simple = doc.evaluate_simple_bindings();
    let sections = doc.section_views();

    let payload = json!({
        "exists": true,
        "path": paths.rel_to_root(&path),
        "status": status,
        "options": options,
        "mouse": mouse,
        "options_meta": TRUEKEYS_OPTIONS_META,
        "mouse_meta": TRUEKEYS_MOUSE_META,
        "simple_bindings": simple,
        "sections": sections,
        "action_names_count": action_names_count,
        "action_names": action_names,
    });
    (Some(doc), payload)
}

pub fn save_truekeys_changes(
    ctx: &AppContext,
    options_patch: &BTreeMap<String, String>,
    mouse_patch: &BTreeMap<String, String>,
    simple_rebinds: &[SimpleRebindOp],
    expert_ops: &[ExpertOp],
    allow_live_reload: bool,
    wait_status_ms: u64,
) -> ApiResult<(WriteOutcome, TrueKeysStatus)> {
    let game_running = ctx.locks.is_game_running();
    let snap = ctx.locks.snapshot();

    if game_running {
        if !allow_live_reload {
            return Err(ApiError::locked(
                "Cannot edit bin/truekeys.ini while the game is running (unlock live-reload controls to edit live)",
            ));
        }
        if !snap.truekeys_loaded_at_boot {
            return Err(ApiError::locked(
                "TrueKeys was not loaded at boot — live edits would not take effect. Close the game to edit.",
            ));
        }
    }

    let path = ctx.paths.bin_truekeys_ini();
    if !path.is_file() {
        return Err(ApiError::not_found("bin/truekeys.ini does not exist"));
    }

    let bytes = std::fs::read(&path)?;
    let mut doc = TrueKeysDoc::parse(&bytes);

    for (k, raw_v) in options_patch {
        let valid = validate_truekeys_setting("options", k, raw_v)?;
        let is_optional_numeric = TRUEKEYS_OPTIONS_META
            .iter()
            .find(|m| m.key.eq_ignore_ascii_case(k))
            .is_some_and(|m| m.default_value.is_empty() && matches!(m.kind, "int" | "float"));
        if valid.is_empty() && is_optional_numeric {
            doc.remove_section_kv("options", k);
        } else {
            doc.set_section_kv("options", k, &valid);
        }
    }
    for (k, raw_v) in mouse_patch {
        let valid = validate_truekeys_setting("mouse", k, raw_v)?;
        doc.set_section_kv("mouse", k, &valid);
    }
    for rebind in simple_rebinds {
        doc.apply_simple_rebind(&rebind.id, &rebind.key)?;
    }
    for op in expert_ops {
        doc.apply_expert_op(op)?;
    }

    let _ = backup::ensure_baseline(&ctx.paths, &path, "truekeys_ini");
    let new_bytes = doc.to_bytes();
    let policy = WritePolicy::live_reloadable("controls", "update_truekeys_ini", allow_live_reload);
    let outcome = atomic_write_bytes(ctx, &path, &new_bytes, &policy)?;

    // If live-editing while running and caller requested status polling, wait up to clamped 2000ms.
    if game_running && allow_live_reload && outcome.changed && wait_status_ms > 0 {
        let wait = wait_status_ms.min(2000);
        std::thread::sleep(std::time::Duration::from_millis(wait));
    }

    let status = read_truekeys_status(&ctx.paths.bin_truekeys_status());
    Ok((outcome, status))
}
