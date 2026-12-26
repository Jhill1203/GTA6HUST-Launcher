use crate::core::paths::ConsoleTier;
use crate::native_ui::bridge::RpcResponseMsg;
use crate::native_ui::modals::key_capture::{
    CaptureMode, CaptureOutcome, CaptureRequest, KeyCaptureModal, KeyDialect,
};
use crate::native_ui::state::{DirtyDraft, Route, SharedAppState};
use crate::native_ui::theme;
use crate::native_ui::views::LauncherView;
use crate::native_ui::widgets::{self, BadgeTone};
use crate::services::controls::bindings::{BINDINGS_OPTIONS, BINDINGS_SLOTS, RESTART_ONLY_KEYS};
use crate::services::controls::mod_hotkeys::{
    DRIVING_OVERHAUL_PAD_KEYS, DRIVING_OVERHAUL_VK_KEYS, KEROSENE_HOTKEY_KEYS, KEROSENE_PAD_KEYS,
    KeroseneKeybindMacro,
};
use crate::services::controls::truekeys::{TRUEKEYS_MOUSE_META, TRUEKEYS_OPTIONS_META};
use crate::services::controls::vk_map::{
    DRIVING_OVERHAUL_PAD_BUTTONS, lookup_by_any_name, vk_decimal_label,
};
use egui::{
    Align, Align2, Area, Color32, ComboBox, CornerRadius, Frame, Id, Layout, Margin, Order, Pos2,
    RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

// ============================================================================
// Deserialized Snapshots matching `src/services/controls/*` verbatim
// ============================================================================

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ControlsSnapshot {
    console: String,
    arbitration: ArbitrationDto,
    truekeys: TrueKeysDto,
    bindings: BindingsDto,
    dualsense: DualSenseDto,
    mod_hotkeys: ModHotkeysDto,
    conflicts: ConflictReportDto,
    live_reload_status: LiveReloadStatusDto,
    baselines: BaselinesDto,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ArbitrationDto {
    active_engine: String,
    truekeys_dll_active: bool,
    truekeys_dll_disabled: bool,
    truekeys_ini_exists: bool,
    truekeys_vodka_on: bool,
    bindings_ini_exists: bool,
    bindings_enabled: bool,
    vise_mnk_installed: bool,
    vise_mnk_status: String,
    warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct TrueKeysStatusDto {
    exists: bool,
    version: Option<String>,
    loads: Option<u64>,
    problems: u64,
    problem_lines: Vec<String>,
    raw: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct SimpleBindingDto {
    id: String,
    category: String,
    label: String,
    about: String,
    descriptor_kind: String,
    key: Option<String>,
    display_label: String,
    custom_fallback: bool,
    custom_reason: Option<String>,
    linked_sections: Vec<String>,
    extra_aliases: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct TrueKeysEntryDto {
    line_index: usize,
    key: String,
    value: String,
    tokens: Vec<String>,
    comment: Option<String>,
    in_generated_block: bool,
    is_synthetic_key: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct TrueKeysSectionDto {
    name: String,
    parent: Option<String>,
    header_line: usize,
    entries: Vec<TrueKeysEntryDto>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct TrueKeysActionNameDto {
    id_hex: String,
    action: String,
    full_name: String,
    mapped: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct TrueKeysDto {
    exists: bool,
    path: String,
    status: TrueKeysStatusDto,
    options: BTreeMap<String, String>,
    mouse: BTreeMap<String, String>,
    simple_bindings: Vec<SimpleBindingDto>,
    sections: Vec<TrueKeysSectionDto>,
    action_names_count: usize,
    action_names: Vec<TrueKeysActionNameDto>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct BindingsDto {
    exists: bool,
    path: String,
    enabled: bool,
    has_explicit_actions: bool,
    options: BTreeMap<String, String>,
    slots: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct DualSenseDto {
    console: String,
    settings_ini_path: String,
    settings_ini_exists: bool,
    settings: BTreeMap<String, String>,
    env_overrides: BTreeMap<String, String>,
    in_game_profile_note: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ViceHookDto {
    exists: bool,
    path: String,
    reload_key: u16,
    reload_key_label: String,
    console_key: Option<u16>,
    console_key_label: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct DrivingOverhaulDto {
    exists: bool,
    path: String,
    keys: BTreeMap<String, u16>,
    key_labels: BTreeMap<String, String>,
    pad_buttons: BTreeMap<String, u8>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct KeroseneDto {
    exists: bool,
    path: String,
    hotkeys: BTreeMap<String, String>,
    pad_combos: BTreeMap<String, String>,
    pad_combo_window: u32,
    keybinds: Vec<KeroseneKeybindMacro>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct WardrobeStudioDto {
    exists: bool,
    path: String,
    mouse_zoom: u8,
    turn_keys_block: u8,
    turn_keys_guard: u8,
    truekeys_arrows: u8,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct NoFilterDto {
    exists: bool,
    path: String,
    compare_key: String,
    hot_reload_enabled: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ViseInputDto {
    exists: bool,
    path: String,
    hide_cursor: bool,
    enable_luau_watch: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ReadOnlyHotkeyDto {
    source: String,
    file: String,
    key: String,
    description: String,
    active: bool,
    category: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ModHotkeysDto {
    vicehook: ViceHookDto,
    driving_overhaul: DrivingOverhaulDto,
    kerosene: KeroseneDto,
    wardrobe_studio: WardrobeStudioDto,
    nofilter: NoFilterDto,
    vise: ViseInputDto,
    read_only_hotkeys: Vec<ReadOnlyHotkeyDto>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ConflictSourceDto {
    origin: String,
    section: String,
    action: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ConflictItemDto {
    severity: String,
    key: String,
    context: String,
    message: String,
    suggestion: Option<String>,
    sources: Vec<ConflictSourceDto>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ConflictReportDto {
    error_count: usize,
    warning_count: usize,
    info_count: usize,
    items: Vec<ConflictItemDto>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct LiveReloadStatusDto {
    game_running: bool,
    truekeys_eligible: bool,
    bindings_eligible: bool,
    nofilter_eligible: bool,
    restart_only_locked: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct BaselinesDto {
    has_truekeys_baseline: bool,
    has_truekeys_before_w4: bool,
}

// ============================================================================
// UI Navigation, Drafts & Capture Routing
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ControlsTab {
    #[default]
    TrueKeys,
    Bindings,
    DualSense,
    ModHotkeys,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TrueKeysMode {
    #[default]
    Simple,
    Expert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SimpleCategory {
    #[default]
    All,
    OnFoot,
    CombatAim,
    Vehicle,
    Aircraft,
    MenuMap,
    MouseCamera,
    BehaviorTiming,
}

impl SimpleCategory {
    const ALL: &'static [SimpleCategory] = &[
        SimpleCategory::All,
        SimpleCategory::OnFoot,
        SimpleCategory::CombatAim,
        SimpleCategory::Vehicle,
        SimpleCategory::Aircraft,
        SimpleCategory::MenuMap,
        SimpleCategory::MouseCamera,
        SimpleCategory::BehaviorTiming,
    ];

    fn label(self) -> &'static str {
        match self {
            SimpleCategory::All => "All Bindings",
            SimpleCategory::OnFoot => "On Foot",
            SimpleCategory::CombatAim => "Combat & Aim",
            SimpleCategory::Vehicle => "Vehicle",
            SimpleCategory::Aircraft => "Aircraft",
            SimpleCategory::MenuMap => "Menu & Map",
            SimpleCategory::MouseCamera => "Mouse & Camera",
            SimpleCategory::BehaviorTiming => "Behavior & Timing",
        }
    }

    fn backend_key(self) -> Option<&'static str> {
        match self {
            SimpleCategory::OnFoot => Some("on_foot"),
            SimpleCategory::CombatAim => Some("combat_aim"),
            SimpleCategory::Vehicle => Some("vehicle"),
            SimpleCategory::Aircraft => Some("aircraft"),
            SimpleCategory::MenuMap => Some("menu_map"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BindingsFilter {
    #[default]
    All,
    Options,
    OnFoot,
    Combat,
    Gamepad,
    Vehicle,
    Aircraft,
    Menu,
    Minigame,
}

impl BindingsFilter {
    const ALL: &'static [(BindingsFilter, &'static str)] = &[
        (BindingsFilter::All, "All"),
        (BindingsFilter::Options, "Options (15)"),
        (BindingsFilter::OnFoot, "On Foot"),
        (BindingsFilter::Combat, "Combat"),
        (BindingsFilter::Gamepad, "Gamepad"),
        (BindingsFilter::Vehicle, "Vehicle"),
        (BindingsFilter::Aircraft, "Aircraft"),
        (BindingsFilter::Menu, "Menu"),
        (BindingsFilter::Minigame, "Minigame"),
    ];

    fn slot_category(self) -> Option<&'static str> {
        match self {
            BindingsFilter::OnFoot => Some("on_foot"),
            BindingsFilter::Combat => Some("combat"),
            BindingsFilter::Gamepad => Some("gamepad"),
            BindingsFilter::Vehicle => Some("vehicle"),
            BindingsFilter::Aircraft => Some("aircraft"),
            BindingsFilter::Menu => Some("menu"),
            BindingsFilter::Minigame => Some("minigame"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ConflictFilter {
    #[default]
    All,
    Errors,
    Warnings,
    Shadows,
}

#[derive(Debug, Clone, Default)]
struct TrueKeysDraft {
    options: BTreeMap<String, String>,
    mouse: BTreeMap<String, String>,
    simple_rebinds: BTreeMap<String, String>,
    expert_updates: BTreeMap<usize, (String, String, bool, bool)>,
    expert_deletes: BTreeMap<usize, (bool, bool)>,
    expert_adds: Vec<(String, String, String)>,
}

impl TrueKeysDraft {
    fn is_empty(&self) -> bool {
        self.options.is_empty()
            && self.mouse.is_empty()
            && self.simple_rebinds.is_empty()
            && self.expert_updates.is_empty()
            && self.expert_deletes.is_empty()
            && self.expert_adds.is_empty()
    }

    fn clear(&mut self) {
        self.options.clear();
        self.mouse.clear();
        self.simple_rebinds.clear();
        self.expert_updates.clear();
        self.expert_deletes.clear();
        self.expert_adds.clear();
    }
}

#[derive(Debug, Clone, Default)]
struct BindingsDraft {
    options: BTreeMap<String, String>,
    slots: BTreeMap<String, String>,
}

impl BindingsDraft {
    fn is_empty(&self) -> bool {
        self.options.is_empty() && self.slots.is_empty()
    }

    fn clear(&mut self) {
        self.options.clear();
        self.slots.clear();
    }
}

#[derive(Debug, Clone, Default)]
struct DualSenseDraft {
    settings: BTreeMap<String, String>,
    env_overrides: BTreeMap<String, Option<String>>,
}

impl DualSenseDraft {
    fn is_empty(&self) -> bool {
        self.settings.is_empty() && self.env_overrides.is_empty()
    }

    fn clear(&mut self) {
        self.settings.clear();
        self.env_overrides.clear();
    }
}

#[derive(Debug, Clone, Default)]
struct ModHotkeysDraft {
    vicehook_reload: Option<u16>,
    vicehook_console: Option<Option<u16>>,
    driving_keys: BTreeMap<String, u16>,
    driving_pads: BTreeMap<String, u8>,
    kerosene_hotkeys: BTreeMap<String, String>,
    kerosene_pads: BTreeMap<String, String>,
    kerosene_window: Option<u32>,
    kerosene_keybinds: Option<Vec<KeroseneKeybindMacro>>,
    wardrobe: BTreeMap<String, u8>,
    nofilter_compare: Option<String>,
    vise_hide_cursor: Option<bool>,
}

impl ModHotkeysDraft {
    fn is_empty(&self) -> bool {
        self.vicehook_reload.is_none()
            && self.vicehook_console.is_none()
            && self.driving_keys.is_empty()
            && self.driving_pads.is_empty()
            && self.kerosene_hotkeys.is_empty()
            && self.kerosene_pads.is_empty()
            && self.kerosene_window.is_none()
            && self.kerosene_keybinds.is_none()
            && self.wardrobe.is_empty()
            && self.nofilter_compare.is_none()
            && self.vise_hide_cursor.is_none()
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Debug, Clone)]
enum CaptureTarget {
    TrueKeysSimple(String),
    TrueKeysOption(String),
    TrueKeysExpertAdd,
    TrueKeysExpertEdit,
    BindingsSlotSingle(String),
    BindingsSlotAddKey(String),
    ViceHookReload,
    ViceHookConsole,
    DrivingOverhaulVk(String),
    DrivingOverhaulPad(String),
    KeroseneHotkey(String),
    KerosenePad(String),
    KeroseneMacroChord(usize),
    KeroseneMacroPad(usize),
    NoFilterCompare,
}

#[derive(Debug, Clone)]
struct PostSaveRollback {
    backup_id: Option<String>,
    problems: u64,
    problem_lines: Vec<String>,
}

const DSL_CHIPS: &[&str] = &[
    "tap:", "short:", "hold:", "toggle:", "key:", "pad:", "weapon:", "layer:", "@",
];

const LIGHTBAR_SWATCHES: &[(&str, &str, Option<Color32>)] = &[
    ("Default", "", None),
    ("Off", "off", Some(Color32::from_rgb(0x28, 0x22, 0x36))),
    ("Blue", "blue", Some(Color32::from_rgb(0x25, 0x63, 0xEB))),
    ("Red", "red", Some(Color32::from_rgb(0xEF, 0x44, 0x44))),
    ("Amber", "amber", Some(Color32::from_rgb(0xF5, 0x9E, 0x0B))),
    ("Vice Pink", "#F24998", Some(Color32::from_rgb(0xF2, 0x49, 0x98))),
    ("White", "white", Some(Color32::from_rgb(0xF4, 0xF4, 0xFA))),
];

const DS_HAPTICS_GAINS: &[&str] = &[
    "default", "-12 dB", "-9 dB", "-6 dB", "-3 dB", "0 dB", "+3 dB", "+6 dB", "+9 dB", "+12 dB",
];

/// Complete Pure-Native **Controls & Bindings Lab** (`Wave 3B: ui-controls`).
#[derive(Default)]
pub struct ControlsView {
    snapshot: Option<ControlsSnapshot>,
    loaded_console: Option<ConsoleTier>,
    loading: bool,
    load_error: Option<String>,
    saving: bool,

    // Navigation & filter state
    active_tab: ControlsTab,
    tk_mode: TrueKeysMode,
    simple_cat: SimpleCategory,
    simple_search: String,
    simple_modified_only: bool,

    // Expert Mode state
    expert_selected_section: String,
    expert_search: String,
    expert_unlock_protected: bool,
    expert_editing_line: Option<usize>,
    expert_edit_key: String,
    expert_edit_value: String,
    expert_add_key: String,
    expert_add_value: String,
    expert_action_query: String,
    expert_show_action_picker: bool,
    lazy_action_names: Vec<TrueKeysActionNameDto>,
    action_names_loading: bool,

    // Bindings tab state
    bindings_filter: BindingsFilter,
    bindings_search: String,

    // DualSense tab state
    lightbar_hex_input: String,

    // Mod Hotkeys & Conflicts state
    conflict_filter: ConflictFilter,
    mod_hotkeys_search: String,
    kerosene_show_hotkeys: bool,
    kerosene_show_pads: bool,
    kerosene_show_macros: bool,

    // Safety & Live-Reload state
    live_reload_unlocked: bool,
    confirm_switch_engine: Option<String>, // "truekeys" | "hustler"
    post_save_rollback: Option<PostSaveRollback>,

    // Staged drafts
    tk_draft: TrueKeysDraft,
    bindings_draft: BindingsDraft,
    dualsense_draft: DualSenseDraft,
    mod_hotkeys_draft: ModHotkeysDraft,

    // Native Zero-Global-Hook Key Capture modal
    capture_modal: KeyCaptureModal,
    active_capture_target: Option<CaptureTarget>,
    screenshot_modal_opened: bool,
}

impl ControlsView {
    fn load_state(&mut self, state: &SharedAppState) {
        self.loading = true;
        self.load_error = None;
        self.loaded_console = Some(state.console_tier);
        state.rpc.call(
            "ctrl:get_state",
            "controls:get_state",
            json!({
                "console": state.console_tier.as_str(),
                "include_action_names": false,
                "include_vk_table": false,
            }),
        );
    }

    fn request_action_names_if_needed(&mut self, state: &SharedAppState) {
        if self.lazy_action_names.is_empty() && !self.action_names_loading {
            self.action_names_loading = true;
            state
                .rpc
                .call("ctrl:get_action_names", "controls:get_action_names", json!({}));
        }
    }

    fn release_action_names(&mut self) {
        self.lazy_action_names.clear();
        self.lazy_action_names.shrink_to_fit();
        self.action_names_loading = false;
    }

    fn apply_requested_subtab(&mut self, state: &mut SharedAppState) {
        if let Some(sub) = state.take_requested_subtab(Route::Controls) {
            match sub.trim().to_ascii_lowercase().as_str() {
                "mod_hotkeys" | "conflicts" | "hotkeys" => {
                    self.active_tab = ControlsTab::ModHotkeys;
                }
                "dualsense" | "controller" => {
                    self.active_tab = ControlsTab::DualSense;
                }
                "bindings" | "hustler" => {
                    self.active_tab = ControlsTab::Bindings;
                }
                "truekeys" | "simple" => {
                    self.active_tab = ControlsTab::TrueKeys;
                    self.tk_mode = TrueKeysMode::Simple;
                }
                "expert" => {
                    self.active_tab = ControlsTab::TrueKeys;
                    self.tk_mode = TrueKeysMode::Expert;
                }
                _ => {}
            }
        }
    }

    fn has_any_draft(&self) -> bool {
        !self.tk_draft.is_empty()
            || !self.bindings_draft.is_empty()
            || !self.dualsense_draft.is_empty()
            || !self.mod_hotkeys_draft.is_empty()
    }

    fn sync_dirty(&self, state: &mut SharedAppState) {
        let mut lines = Vec::new();
        for (id, k) in &self.tk_draft.simple_rebinds {
            let label = self
                .snapshot
                .as_ref()
                .and_then(|s| s.truekeys.simple_bindings.iter().find(|b| &b.id == id))
                .map(|b| b.label.as_str())
                .unwrap_or(id.as_str());
            lines.push(format!("TrueKeys: {label} -> {k}"));
        }
        for (k, v) in &self.tk_draft.mouse {
            lines.push(format!("TrueKeys [mouse]: {k} = {v}"));
        }
        for (k, v) in &self.tk_draft.options {
            lines.push(format!("TrueKeys [options]: {k} = {v}"));
        }
        for (idx, (k, v, _, _)) in &self.tk_draft.expert_updates {
            lines.push(format!("TrueKeys Expert line {}: {k} = {v}", idx + 1));
        }
        for idx in self.tk_draft.expert_deletes.keys() {
            lines.push(format!("TrueKeys Expert delete line {}", idx + 1));
        }
        for (sec, k, v) in &self.tk_draft.expert_adds {
            lines.push(format!("TrueKeys [{sec}] add: {k} = {v}"));
        }
        for (k, v) in &self.bindings_draft.options {
            lines.push(format!("bindings.ini option: {k} = {v}"));
        }
        for (k, v) in &self.bindings_draft.slots {
            lines.push(format!("bindings.ini slot: {k} = {v}"));
        }
        for (k, v) in &self.dualsense_draft.settings {
            lines.push(format!("settings.ini: {k} = {v}"));
        }
        for (k, v) in &self.dualsense_draft.env_overrides {
            let disp = v.as_deref().unwrap_or("default");
            lines.push(format!("Launch Env: {k} = {disp}"));
        }
        if let Some(vk) = self.mod_hotkeys_draft.vicehook_reload {
            lines.push(format!("ViceHook.ini: reload_key = {}", vk_decimal_label(vk)));
        }
        if let Some(opt_vk) = self.mod_hotkeys_draft.vicehook_console {
            let disp = opt_vk
                .map(vk_decimal_label)
                .unwrap_or_else(|| "Unset".to_string());
            lines.push(format!("ViceHook.ini: console_key = {disp}"));
        }
        for (k, vk) in &self.mod_hotkeys_draft.driving_keys {
            lines.push(format!("DrivingOverhaul.ini: {k} = {}", vk_decimal_label(*vk)));
        }
        for (k, pad) in &self.mod_hotkeys_draft.driving_pads {
            lines.push(format!("DrivingOverhaul.ini: {k} = {pad}"));
        }
        for (k, v) in &self.mod_hotkeys_draft.kerosene_hotkeys {
            lines.push(format!("Kerosene: {k} = {v}"));
        }
        for (k, v) in &self.mod_hotkeys_draft.kerosene_pads {
            lines.push(format!("Kerosene pad: {k} = {v}"));
        }
        if let Some(w) = self.mod_hotkeys_draft.kerosene_window {
            lines.push(format!("Kerosene: pad_combo_window = {w} ms"));
        }
        if let Some(ref kb) = self.mod_hotkeys_draft.kerosene_keybinds {
            lines.push(format!("Kerosene: {} custom keybind macros", kb.len()));
        }
        for (k, v) in &self.mod_hotkeys_draft.wardrobe {
            lines.push(format!("WardrobeStudio.ini [Shop]: {k} = {v}"));
        }
        if let Some(ref ck) = self.mod_hotkeys_draft.nofilter_compare {
            let disp = if ck.is_empty() { "Unbound" } else { ck.as_str() };
            lines.push(format!("nofilter.luau: compare_key = {disp}"));
        }
        if let Some(hc) = self.mod_hotkeys_draft.vise_hide_cursor {
            lines.push(format!("vise.ini: hide_cursor = {hc}"));
        }

        if lines.is_empty() {
            state.set_dirty(Route::Controls, None);
        } else {
            let count = lines.len();
            state.set_dirty(
                Route::Controls,
                Some(DirtyDraft {
                    view: Route::Controls,
                    label: "Controls & Bindings Lab".to_string(),
                    count,
                    summary_lines: lines,
                }),
            );
        }
    }

    fn clear_all_drafts(&mut self, state: &mut SharedAppState) {
        self.tk_draft.clear();
        self.bindings_draft.clear();
        self.dualsense_draft.clear();
        self.mod_hotkeys_draft.clear();
        self.expert_editing_line = None;
        self.sync_dirty(state);
    }

    fn commit_all_drafts(&mut self, state: &mut SharedAppState) {
        let game_running = state.is_game_running();
        let allow_live = game_running && self.live_reload_unlocked;
        let mut dispatched = false;

        // 1. TrueKeys save
        if !self.tk_draft.is_empty() {
            let simple_rebinds: Vec<Value> = self
                .tk_draft
                .simple_rebinds
                .iter()
                .map(|(id, key)| json!({ "id": id, "key": key }))
                .collect();

            let mut expert_ops: Vec<Value> = Vec::new();
            for (&line_index, (key, value, force_synth, force_gen)) in
                &self.tk_draft.expert_updates
            {
                expert_ops.push(json!({
                    "op": "update_line",
                    "line_index": line_index,
                    "key": key,
                    "value": value,
                    "force_synthetic": force_synth,
                    "force_generated": force_gen,
                }));
            }
            for (&line_index, &(force_synth, force_gen)) in &self.tk_draft.expert_deletes {
                expert_ops.push(json!({
                    "op": "delete_line",
                    "line_index": line_index,
                    "force_synthetic": force_synth,
                    "force_generated": force_gen,
                }));
            }
            for (section, key, value) in &self.tk_draft.expert_adds {
                expert_ops.push(json!({
                    "op": "add_line",
                    "section": section,
                    "key": key,
                    "value": value,
                }));
            }

            state.rpc.call(
                "ctrl:save_truekeys",
                "controls:save_truekeys",
                json!({
                    "allow_live_reload": allow_live,
                    "wait_status_ms": if allow_live { 1500 } else { 0 },
                    "options": self.tk_draft.options,
                    "mouse": self.tk_draft.mouse,
                    "simple_rebinds": simple_rebinds,
                    "expert_ops": expert_ops,
                }),
            );
            dispatched = true;
        }

        // 2. Hustler Built-In bindings.ini save
        if !self.bindings_draft.is_empty() {
            state.rpc.call(
                "ctrl:save_bindings",
                "controls:save_bindings",
                json!({
                    "allow_live_reload": allow_live,
                    "seed_defaults_if_empty": true,
                    "options": self.bindings_draft.options,
                    "slots": self.bindings_draft.slots,
                }),
            );
            dispatched = true;
        }

        // 3. DualSense settings.ini + LARP_* env save (game-closed only)
        if !self.dualsense_draft.is_empty() {
            if game_running {
                state.push_toast(
                    BadgeTone::Gold,
                    "DualSense Locked While Running",
                    "Close the game to save DualSense settings.ini and launch env overrides.",
                );
            } else {
                let mut env_map = serde_json::Map::new();
                for (k, v) in &self.dualsense_draft.env_overrides {
                    match v {
                        Some(s) if !s.trim().is_empty() => {
                            env_map.insert(k.clone(), Value::String(s.clone()));
                        }
                        _ => {
                            env_map.insert(k.clone(), Value::Null);
                        }
                    }
                }
                state.rpc.call(
                    "ctrl:save_dualsense",
                    "controls:save_dualsense",
                    json!({
                        "console": state.console_tier.as_str(),
                        "settings": self.dualsense_draft.settings,
                        "env_overrides": Value::Object(env_map),
                    }),
                );
                dispatched = true;
            }
        }

        // 4. Mod Hotkeys save
        if !self.mod_hotkeys_draft.is_empty() {
            let mut payload = serde_json::Map::new();
            payload.insert("allow_live_reload".to_string(), Value::Bool(allow_live));

            if self.mod_hotkeys_draft.vicehook_reload.is_some()
                || self.mod_hotkeys_draft.vicehook_console.is_some()
            {
                let mut vh = serde_json::Map::new();
                if let Some(rk) = self.mod_hotkeys_draft.vicehook_reload {
                    vh.insert("reload_key".to_string(), json!(rk));
                }
                if let Some(opt_ck) = self.mod_hotkeys_draft.vicehook_console {
                    vh.insert(
                        "console_key".to_string(),
                        opt_ck.map(|v| json!(v)).unwrap_or(Value::Null),
                    );
                }
                payload.insert("vicehook".to_string(), Value::Object(vh));
            }

            if !self.mod_hotkeys_draft.driving_keys.is_empty()
                || !self.mod_hotkeys_draft.driving_pads.is_empty()
            {
                payload.insert(
                    "driving_overhaul".to_string(),
                    json!({
                        "keys": self.mod_hotkeys_draft.driving_keys,
                        "pad_buttons": self.mod_hotkeys_draft.driving_pads,
                    }),
                );
            }

            if !self.mod_hotkeys_draft.kerosene_hotkeys.is_empty()
                || !self.mod_hotkeys_draft.kerosene_pads.is_empty()
                || self.mod_hotkeys_draft.kerosene_window.is_some()
                || self.mod_hotkeys_draft.kerosene_keybinds.is_some()
            {
                let mut ks = serde_json::Map::new();
                if !self.mod_hotkeys_draft.kerosene_hotkeys.is_empty() {
                    ks.insert("hotkeys".to_string(), json!(self.mod_hotkeys_draft.kerosene_hotkeys));
                }
                if !self.mod_hotkeys_draft.kerosene_pads.is_empty() {
                    ks.insert("pad_combos".to_string(), json!(self.mod_hotkeys_draft.kerosene_pads));
                }
                if let Some(w) = self.mod_hotkeys_draft.kerosene_window {
                    ks.insert("pad_combo_window".to_string(), json!(w));
                }
                if let Some(ref kb) = self.mod_hotkeys_draft.kerosene_keybinds {
                    ks.insert("keybinds".to_string(), json!(kb));
                }
                payload.insert("kerosene".to_string(), Value::Object(ks));
            }

            if !self.mod_hotkeys_draft.wardrobe.is_empty() {
                payload.insert(
                    "wardrobe_studio".to_string(),
                    json!(self.mod_hotkeys_draft.wardrobe),
                );
            }

            if let Some(ref ck) = self.mod_hotkeys_draft.nofilter_compare {
                payload.insert("nofilter".to_string(), json!({ "compare_key": ck }));
            }

            if let Some(hc) = self.mod_hotkeys_draft.vise_hide_cursor {
                payload.insert("vise".to_string(), json!({ "hide_cursor": hc }));
            }

            state.rpc.call(
                "ctrl:save_mod_hotkeys",
                "controls:save_mod_hotkeys",
                Value::Object(payload),
            );
            dispatched = true;
        }

        if dispatched {
            self.saving = true;
        }
    }

    fn open_capture(&mut self, target: CaptureTarget, req: CaptureRequest, state: &SharedAppState) {
        self.active_capture_target = Some(target);
        self.capture_modal.open(req, state);
    }

    fn apply_capture_outcome(
        &mut self,
        target: CaptureTarget,
        outcome: CaptureOutcome,
        state: &mut SharedAppState,
    ) {
        if outcome == CaptureOutcome::Cancelled {
            return;
        }
        let Some(snap) = self.snapshot.clone() else {
            return;
        };

        match target {
            CaptureTarget::TrueKeysSimple(action_id) => {
                let new_val = match outcome {
                    CaptureOutcome::Bound(v) => v,
                    CaptureOutcome::Unbound => String::new(),
                    _ => return,
                };
                let orig = snap
                    .truekeys
                    .simple_bindings
                    .iter()
                    .find(|b| b.id == action_id)
                    .and_then(|b| b.key.as_deref())
                    .unwrap_or("");
                if new_val.eq_ignore_ascii_case(orig) {
                    self.tk_draft.simple_rebinds.remove(&action_id);
                } else {
                    self.tk_draft.simple_rebinds.insert(action_id, new_val);
                }
            }
            CaptureTarget::TrueKeysOption(opt_key) => {
                let new_val = match outcome {
                    CaptureOutcome::Bound(v) => v,
                    CaptureOutcome::Unbound => String::new(),
                    _ => return,
                };
                let orig = snap
                    .truekeys
                    .options
                    .get(&opt_key)
                    .map(|s| s.as_str())
                    .unwrap_or("");
                if new_val == orig {
                    self.tk_draft.options.remove(&opt_key);
                } else {
                    self.tk_draft.options.insert(opt_key, new_val);
                }
            }
            CaptureTarget::TrueKeysExpertAdd => {
                if let CaptureOutcome::Bound(v) = outcome {
                    self.expert_add_key = v;
                }
            }
            CaptureTarget::TrueKeysExpertEdit => {
                if let CaptureOutcome::Bound(v) = outcome {
                    self.expert_edit_key = v;
                }
            }
            CaptureTarget::BindingsSlotSingle(slot_key) => {
                let new_val = match outcome {
                    CaptureOutcome::Bound(v) => v,
                    CaptureOutcome::Unbound => "none".to_string(),
                    _ => return,
                };
                self.set_bindings_slot(&snap, &slot_key, new_val);
            }
            CaptureTarget::BindingsSlotAddKey(slot_key) => {
                let CaptureOutcome::Bound(v) = outcome else {
                    return;
                };
                let cur = self.effective_bindings_slot(&snap, &slot_key);
                let mut keys: Vec<String> = split_hustler_keys(&cur);
                if !keys.iter().any(|k| k.eq_ignore_ascii_case(&v)) {
                    keys.push(v);
                }
                let joined = if keys.is_empty() {
                    "none".to_string()
                } else {
                    keys.join(", ")
                };
                self.set_bindings_slot(&snap, &slot_key, joined);
            }
            CaptureTarget::ViceHookReload => {
                let vk = match outcome {
                    CaptureOutcome::Bound(s) => s.parse::<u16>().unwrap_or(0),
                    CaptureOutcome::Unbound => 0,
                    _ => return,
                };
                if vk == snap.mod_hotkeys.vicehook.reload_key {
                    self.mod_hotkeys_draft.vicehook_reload = None;
                } else {
                    self.mod_hotkeys_draft.vicehook_reload = Some(vk);
                }
            }
            CaptureTarget::ViceHookConsole => {
                let opt_vk = match outcome {
                    CaptureOutcome::Bound(s) => s.parse::<u16>().ok(),
                    CaptureOutcome::Unbound => None,
                    _ => return,
                };
                if opt_vk == snap.mod_hotkeys.vicehook.console_key {
                    self.mod_hotkeys_draft.vicehook_console = None;
                } else {
                    self.mod_hotkeys_draft.vicehook_console = Some(opt_vk);
                }
            }
            CaptureTarget::DrivingOverhaulVk(k) => {
                let vk = match outcome {
                    CaptureOutcome::Bound(s) => s.parse::<u16>().unwrap_or(0),
                    CaptureOutcome::Unbound => 0,
                    _ => return,
                };
                let orig = snap.mod_hotkeys.driving_overhaul.keys.get(&k).copied().unwrap_or(0);
                if vk == orig {
                    self.mod_hotkeys_draft.driving_keys.remove(&k);
                } else {
                    self.mod_hotkeys_draft.driving_keys.insert(k, vk);
                }
            }
            CaptureTarget::DrivingOverhaulPad(k) => {
                let idx = match outcome {
                    CaptureOutcome::Bound(s) => s.parse::<u8>().unwrap_or(0),
                    CaptureOutcome::Unbound => 0,
                    _ => return,
                };
                let orig = snap
                    .mod_hotkeys
                    .driving_overhaul
                    .pad_buttons
                    .get(&k)
                    .copied()
                    .unwrap_or(0);
                if idx == orig {
                    self.mod_hotkeys_draft.driving_pads.remove(&k);
                } else {
                    self.mod_hotkeys_draft.driving_pads.insert(k, idx);
                }
            }
            CaptureTarget::KeroseneHotkey(k) => {
                let val = match outcome {
                    CaptureOutcome::Bound(v) => v,
                    CaptureOutcome::Auto => "auto".to_string(),
                    CaptureOutcome::Unbound => {
                        if k == "menu_key" {
                            "auto".to_string()
                        } else {
                            "none".to_string()
                        }
                    }
                    CaptureOutcome::Cancelled => return,
                };
                let orig = snap
                    .mod_hotkeys
                    .kerosene
                    .hotkeys
                    .get(&k)
                    .map(|s| s.as_str())
                    .unwrap_or("none");
                if val.eq_ignore_ascii_case(orig) {
                    self.mod_hotkeys_draft.kerosene_hotkeys.remove(&k);
                } else {
                    self.mod_hotkeys_draft.kerosene_hotkeys.insert(k, val);
                }
            }
            CaptureTarget::KerosenePad(k) => {
                let val = match outcome {
                    CaptureOutcome::Bound(v) => v,
                    CaptureOutcome::Auto => "auto".to_string(),
                    CaptureOutcome::Unbound => "none".to_string(),
                    CaptureOutcome::Cancelled => return,
                };
                let orig = snap
                    .mod_hotkeys
                    .kerosene
                    .pad_combos
                    .get(&k)
                    .map(|s| s.as_str())
                    .unwrap_or("none");
                if val.eq_ignore_ascii_case(orig) {
                    self.mod_hotkeys_draft.kerosene_pads.remove(&k);
                } else {
                    self.mod_hotkeys_draft.kerosene_pads.insert(k, val);
                }
            }
            CaptureTarget::KeroseneMacroChord(idx) => {
                let val = match outcome {
                    CaptureOutcome::Bound(v) => v,
                    CaptureOutcome::Unbound => "none".to_string(),
                    _ => return,
                };
                let list = self
                    .mod_hotkeys_draft
                    .kerosene_keybinds
                    .get_or_insert_with(|| snap.mod_hotkeys.kerosene.keybinds.clone());
                if let Some(m) = list.get_mut(idx) {
                    m.key_chord = val;
                }
            }
            CaptureTarget::KeroseneMacroPad(idx) => {
                let val = match outcome {
                    CaptureOutcome::Bound(v) => v,
                    CaptureOutcome::Unbound => "none".to_string(),
                    _ => return,
                };
                let list = self
                    .mod_hotkeys_draft
                    .kerosene_keybinds
                    .get_or_insert_with(|| snap.mod_hotkeys.kerosene.keybinds.clone());
                if let Some(m) = list.get_mut(idx) {
                    m.pad_combo = val;
                }
            }
            CaptureTarget::NoFilterCompare => {
                let val = match outcome {
                    CaptureOutcome::Bound(v) => v,
                    CaptureOutcome::Unbound => String::new(),
                    _ => return,
                };
                if val.eq_ignore_ascii_case(&snap.mod_hotkeys.nofilter.compare_key) {
                    self.mod_hotkeys_draft.nofilter_compare = None;
                } else {
                    self.mod_hotkeys_draft.nofilter_compare = Some(val);
                }
            }
        }

        self.sync_dirty(state);
    }

    fn effective_bindings_slot(&self, snap: &ControlsSnapshot, slot_key: &str) -> String {
        self.bindings_draft
            .slots
            .get(slot_key)
            .or_else(|| snap.bindings.slots.get(slot_key))
            .cloned()
            .unwrap_or_else(|| "none".to_string())
    }

    fn set_bindings_slot(&mut self, snap: &ControlsSnapshot, slot_key: &str, value: String) {
        let orig = snap
            .bindings
            .slots
            .get(slot_key)
            .map(|s| s.as_str())
            .unwrap_or("none");
        if value.eq_ignore_ascii_case(orig) {
            self.bindings_draft.slots.remove(slot_key);
        } else {
            self.bindings_draft.slots.insert(slot_key.to_string(), value);
        }
    }

    fn can_edit_truekeys(&self, snap: &ControlsSnapshot, game_running: bool) -> bool {
        !game_running || (self.live_reload_unlocked && snap.live_reload_status.truekeys_eligible)
    }

    fn can_edit_bindings_live(&self, snap: &ControlsSnapshot, game_running: bool) -> bool {
        !game_running || (self.live_reload_unlocked && snap.live_reload_status.bindings_eligible)
    }

    fn can_edit_nofilter(&self, snap: &ControlsSnapshot, game_running: bool) -> bool {
        !game_running || (self.live_reload_unlocked && snap.live_reload_status.nofilter_eligible)
    }

    // ========================================================================
    // Rendering Helpers
    // ========================================================================

    fn render_header(&mut self, ui: &mut Ui, snap: &ControlsSnapshot, state: &mut SharedAppState) {
        ui.horizontal(|ui| {
            let sub = format!(
                "{} · TrueKeys, Hustler Built-In, DualSense & Mod Hotkeys",
                state.console_tier.display_name()
            );
            widgets::section_header(ui, "Controls & Bindings Lab", Some(&sub));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let dirty = self.has_any_draft();
                if dirty {
                    let save_lbl = if self.saving {
                        "Saving..."
                    } else if state.is_game_running() && self.live_reload_unlocked {
                        "Save Live-Reload Changes"
                    } else {
                        "Save Changes"
                    };
                    if widgets::gradient_cta_button(
                        ui,
                        save_lbl,
                        None,
                        Vec2::new(168.0, 32.0),
                        !self.saving,
                    )
                    .clicked()
                    {
                        self.commit_all_drafts(state);
                    }
                    if widgets::secondary_button(ui, "Discard Draft").clicked() {
                        self.clear_all_drafts(state);
                    }
                }

                if widgets::secondary_button(ui, "Refresh").clicked() && !self.loading {
                    self.load_state(state);
                }

                let total_issues = snap.conflicts.error_count + snap.conflicts.warning_count;
                if total_issues > 0 {
                    let tone = if snap.conflicts.error_count > 0 {
                        BadgeTone::Crimson
                    } else {
                        BadgeTone::Gold
                    };
                    let lbl = format!(
                        "{} Conflict{}",
                        total_issues,
                        if total_issues == 1 { "" } else { "s" }
                    );
                    if widgets::accent_button(ui, &lbl, tone).clicked() {
                        self.active_tab = ControlsTab::ModHotkeys;
                    }
                }
            });
        });
    }

    fn render_arbitration_banner(
        &mut self,
        ui: &mut Ui,
        snap: &ControlsSnapshot,
        state: &SharedAppState,
    ) {
        let arb = &snap.arbitration;
        let accent = match arb.active_engine.as_str() {
            "truekeys" => theme::accent_teal(),
            "hustler" => theme::accent_gold(),
            "conflict_both" => theme::accent_crimson(),
            _ => theme::accent_coral(),
        };

        widgets::accent_card(ui, accent, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                // 1. TrueKeys pill + live status.txt health
                let (tk_lbl, tk_tone) = if arb.truekeys_dll_active {
                    let ver = snap
                        .truekeys
                        .status
                        .version
                        .as_deref()
                        .unwrap_or("active");
                    (format!("TrueKeys ({ver}) · ACTIVE"), BadgeTone::Mint)
                } else if arb.truekeys_dll_disabled {
                    ("TrueKeys · STANDBY (.disabled)".to_string(), BadgeTone::Muted)
                } else {
                    ("TrueKeys · NOT INSTALLED".to_string(), BadgeTone::Muted)
                };
                widgets::pill_badge(ui, &tk_lbl, tk_tone);

                if snap.truekeys.status.exists {
                    let loads = snap.truekeys.status.loads.unwrap_or(0);
                    let probs = snap.truekeys.status.problems;
                    let stat_txt = format!("status.txt: {loads} loads · {probs} problems");
                    let stat_tone = if probs > 0 {
                        BadgeTone::Crimson
                    } else {
                        BadgeTone::Teal
                    };
                    widgets::pill_badge(ui, &stat_txt, stat_tone);
                }

                // 2. Hustler Built-In pill with resolved `data.bindings.path`
                let b_path = if snap.bindings.path.is_empty() {
                    "bindings.ini"
                } else {
                    snap.bindings.path.as_str()
                };
                let (h_lbl, h_tone) = if arb.bindings_enabled && arb.truekeys_dll_active {
                    (format!("Hustler ({b_path}) · CONFLICT"), BadgeTone::Crimson)
                } else if arb.bindings_enabled {
                    (format!("Hustler ({b_path}) · ACTIVE"), BadgeTone::Gold)
                } else {
                    (format!("Hustler ({b_path}) · STANDBY"), BadgeTone::Muted)
                };
                widgets::pill_badge(ui, &h_lbl, h_tone);

                // 3. VISE MnK auto-standby pill
                let (v_lbl, v_tone) = match arb.vise_mnk_status.as_str() {
                    "standby" => ("VISE MnK · AUTO-STANDBY", BadgeTone::Muted),
                    "active_conflict" => ("VISE MnK · ACTIVE CONFLICT", BadgeTone::Crimson),
                    "disabled" => ("VISE MnK · DISABLED", BadgeTone::Muted),
                    _ => ("VISE MnK · NOT INSTALLED", BadgeTone::Muted),
                };
                widgets::pill_badge(ui, v_lbl, v_tone);

                // Right-aligned guarded engine switch CTA
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let game_running = state.is_game_running();
                    if arb.active_engine == "truekeys" || arb.active_engine == "conflict_both" {
                        if ui
                            .add_enabled(
                                !game_running,
                                egui::Button::new(
                                    RichText::new("Switch to Hustler Built-In")
                                        .font(theme::font_semibold(12.0))
                                        .color(if game_running {
                                            theme::text_muted()
                                        } else {
                                            theme::accent_gold()
                                        }),
                                )
                                .fill(theme::bg_surface_2())
                                .stroke(Stroke::new(1.0, theme::border_strong()))
                                .corner_radius(CornerRadius::same(7)),
                            )
                            .on_disabled_hover_text("Close the game before switching KBM engines.")
                            .clicked()
                        {
                            self.confirm_switch_engine = Some("hustler".to_string());
                        }
                    }
                    if arb.active_engine != "truekeys"
                        && (arb.truekeys_dll_disabled || arb.truekeys_dll_active)
                    {
                        if ui
                            .add_enabled(
                                !game_running,
                                egui::Button::new(
                                    RichText::new("Switch to TrueKeys")
                                        .font(theme::font_semibold(12.0))
                                        .color(if game_running {
                                            theme::text_muted()
                                        } else {
                                            theme::accent_teal()
                                        }),
                                )
                                .fill(theme::with_alpha(theme::accent_teal(), 30))
                                .stroke(Stroke::new(
                                    1.0,
                                    theme::with_alpha(theme::accent_teal(), 120),
                                ))
                                .corner_radius(CornerRadius::same(7)),
                            )
                            .on_disabled_hover_text("Close the game before switching KBM engines.")
                            .clicked()
                        {
                            self.confirm_switch_engine = Some("truekeys".to_string());
                        }
                    }
                });
            });

            if !arb.warnings.is_empty() {
                ui.add_space(6.0);
                for w in &arb.warnings {
                    ui.label(
                        RichText::new(format!("! {w}"))
                            .font(theme::font_body(12.0))
                            .color(theme::accent_gold()),
                    );
                }
            }
        });
    }

    fn render_live_reload_bar(
        &mut self,
        ui: &mut Ui,
        snap: &ControlsSnapshot,
        state: &SharedAppState,
    ) {
        if !state.is_game_running() {
            return;
        }
        let lr = &snap.live_reload_status;
        let tone = if self.live_reload_unlocked {
            BadgeTone::Teal
        } else {
            BadgeTone::Gold
        };

        Frame::new()
            .fill(tone.fill())
            .stroke(Stroke::new(1.0, tone.border()))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Unlock Live-Reload Controls")
                            .font(theme::font_semibold(12.5))
                            .color(tone.accent()),
                    );
                    widgets::toggle_switch(ui, &mut self.live_reload_unlocked, true);

                    if self.live_reload_unlocked {
                        if lr.truekeys_eligible {
                            widgets::pill_badge(ui, "truekeys.ini: HOT RELOAD", BadgeTone::Mint);
                        } else {
                            widgets::pill_badge(
                                ui,
                                "truekeys.ini: NOT LOADED AT BOOT",
                                BadgeTone::Muted,
                            );
                        }
                        if lr.bindings_eligible {
                            widgets::pill_badge(
                                ui,
                                "bindings.ini (live keys): HOT RELOAD",
                                BadgeTone::Mint,
                            );
                        } else {
                            widgets::pill_badge(
                                ui,
                                "bindings.ini: INACTIVE AT BOOT",
                                BadgeTone::Muted,
                            );
                        }
                        if lr.nofilter_eligible {
                            widgets::pill_badge(ui, "nofilter.luau: HOT RELOAD", BadgeTone::Mint);
                        }
                        widgets::pill_badge(
                            ui,
                            "Restart-only & DualSense/Kerosene remain locked",
                            BadgeTone::Gold,
                        );
                    } else {
                        ui.label(
                            RichText::new(
                                "All controls start locked while the game is running. Opt in to edit verified hot-reload targets live with post-save health checks.",
                            )
                            .font(theme::font_body(12.0))
                            .color(theme::text_secondary()),
                        );
                    }
                });
            });
        ui.add_space(8.0);
    }

    fn render_post_save_rollback_banner(&mut self, ui: &mut Ui, state: &SharedAppState) {
        let Some(rb) = self.post_save_rollback.clone() else {
            return;
        };
        let detail = if rb.problem_lines.is_empty() {
            format!(
                "TrueKeys reported {} problem(s) in truekeys-status.txt right after saving.",
                rb.problems
            )
        } else {
            format!(
                "TrueKeys reported {} problem(s): {}",
                rb.problems,
                rb.problem_lines
                    .iter()
                    .take(3)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" | ")
            )
        };
        let action_lbl = rb.backup_id.as_ref().map(|_| "1-Click Rollback");
        if widgets::callout_banner(
            ui,
            BadgeTone::Crimson,
            "TrueKeys Live-Reload Health Check Failed",
            &detail,
            action_lbl,
        ) {
            if let Some(id) = rb.backup_id {
                state.rpc.call(
                    "ctrl:rollback",
                    "backups:restore_backup",
                    json!({ "id": id }),
                );
            }
        }
        ui.add_space(8.0);
    }

    // ========================================================================
    // TAB 1: TRUEKEYS (Simple Mode + Expert Mode)
    // ========================================================================

    fn render_truekeys_tab(
        &mut self,
        ui: &mut Ui,
        snap: &ControlsSnapshot,
        state: &mut SharedAppState,
    ) {
        let game_running = state.is_game_running();
        let can_edit = self.can_edit_truekeys(snap, game_running);

        // Top toolbar inside TrueKeys tab
        ui.horizontal_wrapped(|ui| {
            widgets::segmented_control(
                ui,
                &mut self.tk_mode,
                &[
                    (TrueKeysMode::Simple, "Simple Mode"),
                    (TrueKeysMode::Expert, "Expert Mode (AST)"),
                ],
                true,
            );

            let tk_path = if snap.truekeys.path.is_empty() {
                "bin\\truekeys.ini"
            } else {
                snap.truekeys.path.as_str()
            };
            widgets::pill_badge(ui, tk_path, BadgeTone::Neutral);

            if !can_edit {
                widgets::pill_badge(ui, "LOCKED (GAME RUNNING)", BadgeTone::Gold);
            } else if game_running {
                widgets::pill_badge(ui, "LIVE-RELOAD ENABLED", BadgeTone::Teal);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if snap.baselines.has_truekeys_before_w4 {
                    if ui
                        .add_enabled(
                            !game_running,
                            egui::Button::new(
                                RichText::new("Restore before-w4.bak")
                                    .font(theme::font_semibold(11.5))
                                    .color(if game_running {
                                        theme::text_muted()
                                    } else {
                                        theme::text_secondary()
                                    }),
                            )
                            .fill(theme::bg_surface_2())
                            .stroke(Stroke::new(1.0, theme::border_subtle()))
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        state.rpc.call(
                            "ctrl:reset",
                            "controls:reset_controls",
                            json!({ "target": "truekeys_before_w4" }),
                        );
                    }
                }
                if snap.baselines.has_truekeys_baseline {
                    if ui
                        .add_enabled(
                            !game_running,
                            egui::Button::new(
                                RichText::new("Restore Baseline")
                                    .font(theme::font_semibold(11.5))
                                    .color(if game_running {
                                        theme::text_muted()
                                    } else {
                                        theme::accent_coral()
                                    }),
                            )
                            .fill(theme::bg_surface_2())
                            .stroke(Stroke::new(1.0, theme::border_subtle()))
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        state.rpc.call(
                            "ctrl:reset",
                            "controls:reset_controls",
                            json!({ "target": "truekeys_baseline" }),
                        );
                    }
                }
            });
        });

        ui.add_space(10.0);

        if !snap.truekeys.exists {
            widgets::empty_state(
                ui,
                "bin\\truekeys.ini Not Found",
                "TrueKeys configuration file was not detected in bin\\. Install or re-enable TrueKeys in Mod Manager, or switch to Hustler Built-In.",
                None,
            );
            return;
        }

        match self.tk_mode {
            TrueKeysMode::Simple => self.render_truekeys_simple(ui, snap, state, can_edit),
            TrueKeysMode::Expert => self.render_truekeys_expert(ui, snap, state, can_edit),
        }
    }

    fn render_truekeys_simple(
        &mut self,
        ui: &mut Ui,
        snap: &ControlsSnapshot,
        state: &mut SharedAppState,
        can_edit: bool,
    ) {
        let total_w = ui.available_width();
        let sidebar_w = 196.0_f32;
        let sidebar_inner_w = sidebar_w - 16.0;
        let content_w = (total_w - sidebar_w - 16.0).max(400.0);

        ui.horizontal_top(|ui| {
            // Left Context Sidebar — explicit top-down vertical layout inside Frame
            // so every context item sits cleanly on its own row (zero count stacking!)
            Frame::new()
                .fill(theme::bg_surface_1())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(sidebar_inner_w);
                        ui.set_max_width(sidebar_inner_w);
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.label(
                            RichText::new("CONTEXTS")
                                .font(theme::font_semibold(10.0))
                                .color(theme::text_muted()),
                        );
                        ui.add_space(2.0);

                        for &cat in SimpleCategory::ALL {
                            let active = self.simple_cat == cat;
                            let count = match cat {
                                SimpleCategory::All => snap.truekeys.simple_bindings.len(),
                                SimpleCategory::MouseCamera => TRUEKEYS_MOUSE_META.len(),
                                SimpleCategory::BehaviorTiming => TRUEKEYS_OPTIONS_META.len(),
                                _ => {
                                    let k = cat.backend_key().unwrap_or("");
                                    snap.truekeys
                                        .simple_bindings
                                        .iter()
                                        .filter(|b| b.category == k)
                                        .count()
                                }
                            };
                            let dirty_cat = match cat {
                                SimpleCategory::All => !self.tk_draft.simple_rebinds.is_empty(),
                                SimpleCategory::MouseCamera => !self.tk_draft.mouse.is_empty(),
                                SimpleCategory::BehaviorTiming => !self.tk_draft.options.is_empty(),
                                _ => {
                                    let k = cat.backend_key().unwrap_or("");
                                    snap.truekeys.simple_bindings.iter().any(|b| {
                                        b.category == k
                                            && self.tk_draft.simple_rebinds.contains_key(&b.id)
                                    })
                                }
                            };

                            let row_sz = Vec2::new(sidebar_inner_w, 32.0);
                            let (rect, resp) = ui.allocate_exact_size(row_sz, Sense::click());
                            resp.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::Tab,
                                    true,
                                    active,
                                    cat.label(),
                                )
                            });
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if resp.clicked() {
                                self.simple_cat = cat;
                            }
                            let p = ui.painter();
                            let bg = if active {
                                theme::with_alpha(theme::accent_pink(), 40)
                            } else if resp.hovered() {
                                theme::bg_surface_2()
                            } else {
                                Color32::TRANSPARENT
                            };
                            p.rect_filled(rect, CornerRadius::same(7), bg);
                            if active {
                                p.rect_stroke(
                                    rect,
                                    CornerRadius::same(7),
                                    Stroke::new(1.0, theme::with_alpha(theme::accent_pink(), 130)),
                                    StrokeKind::Inside,
                                );
                            }
                            p.text(
                                Pos2::new(rect.left() + 10.0, rect.center().y),
                                Align2::LEFT_CENTER,
                                cat.label(),
                                theme::font_semibold(12.0),
                                if active {
                                    theme::text_primary()
                                } else {
                                    theme::text_secondary()
                                },
                            );
                            let count_col = if dirty_cat {
                                theme::accent_gold()
                            } else {
                                theme::text_muted()
                            };
                            let right_txt = if dirty_cat {
                                format!("* {count}")
                            } else {
                                count.to_string()
                            };
                            p.text(
                                Pos2::new(rect.right() - 8.0, rect.center().y),
                                Align2::RIGHT_CENTER,
                                right_txt,
                                theme::font_mono(11.0),
                                count_col,
                            );
                        }
                    });
                });

            ui.add_space(6.0);

            // Right content area (strictly bounded width so cards & keycaps stay 100% inside viewport)
            ui.vertical(|ui| {
                ui.set_width(content_w);
                ui.set_max_width(content_w);

                // Search & filter strip
                ui.horizontal(|ui| {
                    ui.add(
                        TextEdit::singleline(&mut self.simple_search)
                            .desired_width(280.0)
                            .hint_text("Search actions, bound keys, or settings..."),
                    );
                    if !self.simple_search.is_empty() && widgets::ghost_button(ui, "Clear").clicked()
                    {
                        self.simple_search.clear();
                    }
                    ui.checkbox(&mut self.simple_modified_only, "Modified Only");
                });
                ui.add_space(8.0);

                match self.simple_cat {
                    SimpleCategory::MouseCamera => {
                        self.render_truekeys_meta_panel(
                            ui,
                            snap,
                            state,
                            "mouse",
                            TRUEKEYS_MOUSE_META,
                            can_edit,
                        );
                    }
                    SimpleCategory::BehaviorTiming => {
                        self.render_truekeys_meta_panel(
                            ui,
                            snap,
                            state,
                            "options",
                            TRUEKEYS_OPTIONS_META,
                            can_edit,
                        );
                    }
                    _ => {
                        self.render_truekeys_simple_list(ui, snap, state, can_edit);
                    }
                }
            });
        });
    }

    fn render_truekeys_simple_list(
        &mut self,
        ui: &mut Ui,
        snap: &ControlsSnapshot,
        state: &mut SharedAppState,
        can_edit: bool,
    ) {
        let q = self.simple_search.trim().to_ascii_lowercase();
        let cat_filter = self.simple_cat.backend_key();

        let filtered: Vec<&SimpleBindingDto> = snap
            .truekeys
            .simple_bindings
            .iter()
            .filter(|b| {
                if let Some(cf) = cat_filter {
                    if b.category != cf {
                        return false;
                    }
                }
                if self.simple_modified_only && !self.tk_draft.simple_rebinds.contains_key(&b.id) {
                    return false;
                }
                if !q.is_empty() {
                    let cur = self
                        .tk_draft
                        .simple_rebinds
                        .get(&b.id)
                        .map(|s| s.as_str())
                        .or(b.key.as_deref())
                        .unwrap_or("");
                    let hay = format!(
                        "{} {} {} {} {}",
                        b.label, b.about, b.id, cur, b.display_label
                    )
                    .to_ascii_lowercase();
                    if !hay.contains(&q) {
                        return false;
                    }
                }
                true
            })
            .collect();

        if filtered.is_empty() {
            widgets::empty_state(
                ui,
                "No Matching Bindings",
                "Try clearing the search query or turning off Modified Only.",
                None,
            );
            return;
        }

        let mut open_expert_sec: Option<String> = None;

        for b in filtered {
            let staged = self.tk_draft.simple_rebinds.get(&b.id).cloned();
            let is_dirty = staged.is_some();
            let current_key = staged
                .as_deref()
                .or(b.key.as_deref())
                .unwrap_or("")
                .to_string();
            let display_key = if current_key.is_empty() {
                "Unbound".to_string()
            } else {
                lookup_by_any_name(&current_key)
                    .map(|d| d.display_label.to_string())
                    .unwrap_or_else(|| current_key.clone())
            };

            let stroke_col = if is_dirty {
                theme::with_alpha(theme::accent_gold(), 160)
            } else {
                theme::border_subtle()
            };

            let card_inner_w = (ui.available_width() - 24.0).max(320.0);
            let right_col_w = if b.custom_fallback && !is_dirty {
                272.0
            } else if is_dirty {
                156.0
            } else {
                112.0
            };
            let left_col_w = (card_inner_w - right_col_w - 12.0).max(180.0);

            Frame::new()
                .fill(theme::bg_surface_1())
                .stroke(Stroke::new(1.0, stroke_col))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.set_width(card_inner_w);
                    ui.set_max_width(card_inner_w);
                    ui.horizontal(|ui| {
                        // Left info column (explicitly constrained so right-hand keycap never clips!)
                        ui.vertical(|ui| {
                            ui.set_width(left_col_w);
                            ui.set_max_width(left_col_w);
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(&b.label)
                                        .font(theme::font_semibold(13.0))
                                        .color(theme::text_primary()),
                                );
                                if b.descriptor_kind == "PairedNativeAndAlias"
                                    || b.descriptor_kind == "MultiSectionAlias"
                                {
                                    let linked = if b.linked_sections.is_empty() {
                                        "Paired".to_string()
                                    } else {
                                        format!("Paired: {}", b.linked_sections.join(" + "))
                                    };
                                    widgets::pill_badge(ui, &linked, BadgeTone::Violet);
                                }
                                if !b.extra_aliases.is_empty() {
                                    let al = if b.extra_aliases.len() > 2 {
                                        format!(
                                            "Also: {}, {} +{}",
                                            b.extra_aliases[0],
                                            b.extra_aliases[1],
                                            b.extra_aliases.len() - 2
                                        )
                                    } else {
                                        format!("Also: {}", b.extra_aliases.join(", "))
                                    };
                                    widgets::pill_badge(ui, &al, BadgeTone::Neutral);
                                }
                                if is_dirty {
                                    widgets::pill_badge(ui, "EDITED", BadgeTone::Gold);
                                }
                            });
                            ui.label(
                                RichText::new(&b.about)
                                    .font(theme::font_body(11.5))
                                    .color(theme::text_muted()),
                            );
                        });

                        // Right keycap / fallback button (100% inside card bounds)
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.set_min_width(right_col_w);
                            if b.custom_fallback && !is_dirty {
                                if widgets::accent_button(ui, "Open in Expert", BadgeTone::Gold)
                                    .clicked()
                                {
                                    open_expert_sec = b.linked_sections.first().cloned();
                                }
                                let reason = b
                                    .custom_reason
                                    .as_deref()
                                    .unwrap_or("Hand-edited custom DSL expression in truekeys.ini");
                                Frame::new()
                                    .fill(BadgeTone::Gold.fill())
                                    .stroke(Stroke::new(1.0, BadgeTone::Gold.border()))
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(Margin::symmetric(8, 2))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new("Custom (edit in Expert Mode)")
                                                .font(theme::font_semibold(11.0))
                                                .color(theme::accent_gold()),
                                        )
                                        .on_hover_text(reason);
                                    });
                            } else {
                                if is_dirty && widgets::ghost_button(ui, "Undo").clicked() {
                                    self.tk_draft.simple_rebinds.remove(&b.id);
                                    self.sync_dirty(state);
                                }
                                let hi = if is_dirty {
                                    Some(theme::accent_gold())
                                } else if current_key.is_empty() {
                                    Some(theme::text_muted())
                                } else {
                                    Some(theme::accent_teal())
                                };
                                let resp = ui
                                    .add_enabled(
                                        can_edit,
                                        egui::Button::new(
                                            RichText::new(&display_key)
                                                .font(theme::font_mono(12.5))
                                                .color(hi.unwrap_or(theme::text_primary())),
                                        )
                                        .fill(theme::with_alpha(
                                            hi.unwrap_or(theme::bg_surface_3()),
                                            if can_edit { 34 } else { 18 },
                                        ))
                                        .stroke(Stroke::new(
                                            1.0,
                                            if can_edit {
                                                hi.unwrap_or(theme::border_strong())
                                            } else {
                                                theme::border_subtle()
                                            },
                                        ))
                                        .corner_radius(CornerRadius::same(6))
                                        .min_size(Vec2::new(86.0, 28.0)),
                                    )
                                    .on_hover_text(if can_edit {
                                        "Click to capture a new key or mouse button"
                                    } else {
                                        "Unlock Live-Reload Controls above or close the game to edit"
                                    });
                                if resp.clicked() {
                                    let subtitle = if b.linked_sections.is_empty() {
                                        format!("TrueKeys Simple Mode · {}", b.descriptor_kind)
                                    } else {
                                        format!(
                                            "TrueKeys Simple Mode · Updates {}",
                                            b.linked_sections.join(", ")
                                        )
                                    };
                                    self.open_capture(
                                        CaptureTarget::TrueKeysSimple(b.id.clone()),
                                        CaptureRequest {
                                            title: format!("Bind: {}", b.label),
                                            subtitle,
                                            mode: CaptureMode::SingleKey,
                                            dialect: KeyDialect::TrueKeys,
                                            current_value: current_key.to_string(),
                                            allow_unbind: true,
                                            allow_auto: false,
                                            action_id: Some(b.id.clone()),
                                            bindings_slot: None,
                                        },
                                        state,
                                    );
                                }
                            }
                        });
                    });
                });
            ui.add_space(4.0);
        }

        if let Some(sec) = open_expert_sec {
            self.tk_mode = TrueKeysMode::Expert;
            self.expert_selected_section = sec;
        }
    }

    fn render_truekeys_meta_panel(
        &mut self,
        ui: &mut Ui,
        snap: &ControlsSnapshot,
        state: &mut SharedAppState,
        section: &str,
        metas: &[crate::services::controls::truekeys::TrueKeysSettingMeta],
        can_edit: bool,
    ) {
        let q = self.simple_search.trim().to_ascii_lowercase();
        let mut changed_any = false;

        for meta in metas {
            let draft_map = if section == "mouse" {
                &self.tk_draft.mouse
            } else {
                &self.tk_draft.options
            };
            let orig_map = if section == "mouse" {
                &snap.truekeys.mouse
            } else {
                &snap.truekeys.options
            };
            let is_dirty = draft_map.contains_key(meta.key);
            if self.simple_modified_only && !is_dirty {
                continue;
            }
            if !q.is_empty() {
                let hay = format!("{} {} {}", meta.key, meta.label, meta.about).to_ascii_lowercase();
                if !hay.contains(&q) {
                    continue;
                }
            }

            let orig_val = orig_map
                .get(meta.key)
                .map(|s| s.as_str())
                .unwrap_or(meta.default_value);
            let cur_val = draft_map
                .get(meta.key)
                .map(|s| s.as_str())
                .unwrap_or(orig_val)
                .to_string();

            let mut next_val: Option<String> = None;

            let meta_card_w = (ui.available_width() - 24.0).max(320.0);
            let meta_right_w = if meta.kind == "text" { 256.0 } else { 156.0 };
            let meta_left_w = (meta_card_w - meta_right_w - 12.0).max(180.0);

            Frame::new()
                .fill(theme::bg_surface_1())
                .stroke(Stroke::new(
                    1.0,
                    if is_dirty {
                        theme::with_alpha(theme::accent_gold(), 160)
                    } else {
                        theme::border_subtle()
                    },
                ))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.set_width(meta_card_w);
                    ui.set_max_width(meta_card_w);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(meta_left_w);
                            ui.set_max_width(meta_left_w);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(meta.label)
                                        .font(theme::font_semibold(12.5))
                                        .color(theme::text_primary()),
                                );
                                ui.label(
                                    RichText::new(meta.key)
                                        .font(theme::font_mono(10.5))
                                        .color(theme::text_muted()),
                                );
                                if is_dirty {
                                    widgets::pill_badge(ui, "EDITED", BadgeTone::Gold);
                                }
                            });
                            ui.label(
                                RichText::new(meta.about)
                                    .font(theme::font_body(11.5))
                                    .color(theme::text_muted()),
                            );
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.set_min_width(meta_right_w);
                            if is_dirty && widgets::ghost_button(ui, "Undo").clicked() {
                                next_val = Some(orig_val.to_string());
                            }

                            match meta.kind {
                                "bool_tf" | "bool_onoff" => {
                                    let mut on = matches!(
                                        cur_val.trim().to_ascii_lowercase().as_str(),
                                        "true" | "on" | "1"
                                    );
                                    if widgets::toggle_switch(ui, &mut on, can_edit).changed() {
                                        let v = if meta.kind == "bool_tf" {
                                            if on { "true" } else { "false" }
                                        } else if on {
                                            "on"
                                        } else {
                                            "off"
                                        };
                                        next_val = Some(v.to_string());
                                    }
                                }
                                "enum" => {
                                    let mut selected = cur_val.clone();
                                    ui.add_enabled_ui(can_edit, |ui| {
                                        ComboBox::from_id_salt(("tk_enum", section, meta.key))
                                            .selected_text(&selected)
                                            .width(126.0)
                                            .show_ui(ui, |ui| {
                                                for &choice in meta.choices {
                                                    if ui
                                                        .selectable_value(
                                                            &mut selected,
                                                            choice.to_string(),
                                                            choice,
                                                        )
                                                        .changed()
                                                    {
                                                        next_val = Some(choice.to_string());
                                                    }
                                                }
                                            });
                                    });
                                }
                                "float" => {
                                    let mut val = cur_val
                                        .parse::<f64>()
                                        .unwrap_or_else(|_| {
                                            meta.default_value.parse::<f64>().unwrap_or(1.0)
                                        });
                                    let min = meta.min.unwrap_or(0.0);
                                    let max = meta.max.unwrap_or(20.0);
                                    ui.add_enabled_ui(can_edit, |ui| {
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut val)
                                                    .range(min..=max)
                                                    .speed(0.05)
                                                    .max_decimals(3),
                                            )
                                            .changed()
                                        {
                                            next_val = Some(format!("{val:.3}")
                                                .trim_end_matches('0')
                                                .trim_end_matches('.')
                                                .to_string());
                                        }
                                    });
                                }
                                "int" => {
                                    let mut text = cur_val.clone();
                                    let resp = ui.add_enabled(
                                        can_edit,
                                        TextEdit::singleline(&mut text)
                                            .desired_width(88.0)
                                            .hint_text(meta.default_value),
                                    );
                                    if resp.changed() {
                                        next_val = Some(text);
                                    }
                                }
                                "key" => {
                                    let disp = if cur_val.trim().is_empty() {
                                        "Unbound".to_string()
                                    } else {
                                        lookup_by_any_name(&cur_val)
                                            .map(|d| d.display_label.to_string())
                                            .unwrap_or_else(|| cur_val.clone())
                                    };
                                    if ui
                                        .add_enabled(
                                            can_edit,
                                            egui::Button::new(
                                                RichText::new(&disp)
                                                    .font(theme::font_mono(12.0))
                                                    .color(theme::accent_teal()),
                                            )
                                            .fill(theme::with_alpha(theme::accent_teal(), 30))
                                            .stroke(Stroke::new(
                                                1.0,
                                                theme::with_alpha(theme::accent_teal(), 120),
                                            ))
                                            .corner_radius(CornerRadius::same(6))
                                            .min_size(Vec2::new(86.0, 26.0)),
                                        )
                                        .clicked()
                                    {
                                        self.open_capture(
                                            CaptureTarget::TrueKeysOption(meta.key.to_string()),
                                            CaptureRequest {
                                                title: format!("Bind: {}", meta.label),
                                                subtitle: format!(
                                                    "TrueKeys [{}] · {}",
                                                    section, meta.key
                                                ),
                                                mode: CaptureMode::SingleKey,
                                                dialect: KeyDialect::TrueKeys,
                                                current_value: cur_val.clone(),
                                                allow_unbind: meta.key != "aim_key",
                                                allow_auto: false,
                                                action_id: None,
                                                bindings_slot: None,
                                            },
                                            state,
                                        );
                                    }
                                }
                                _ => {
                                    let mut text = cur_val.clone();
                                    if ui
                                        .add_enabled(
                                            can_edit,
                                            TextEdit::singleline(&mut text).desired_width(240.0),
                                        )
                                        .changed()
                                    {
                                        next_val = Some(text);
                                    }
                                }
                            }
                        });
                    });
                });

            if let Some(nv) = next_val {
                let target_map = if section == "mouse" {
                    &mut self.tk_draft.mouse
                } else {
                    &mut self.tk_draft.options
                };
                if nv == orig_val {
                    target_map.remove(meta.key);
                } else {
                    target_map.insert(meta.key.to_string(), nv);
                }
                changed_any = true;
            }
            ui.add_space(4.0);
        }

        if changed_any {
            self.sync_dirty(state);
        }
    }

    fn render_truekeys_expert(
        &mut self,
        ui: &mut Ui,
        snap: &ControlsSnapshot,
        state: &mut SharedAppState,
        can_edit: bool,
    ) {
        if snap.truekeys.sections.is_empty() {
            widgets::empty_state(
                ui,
                "No Sections Parsed",
                "truekeys.ini did not contain any sections.",
                None,
            );
            return;
        }
        if self.expert_selected_section.is_empty()
            || !snap
                .truekeys
                .sections
                .iter()
                .any(|s| s.name == self.expert_selected_section)
        {
            self.expert_selected_section = snap.truekeys.sections[0].name.clone();
        }

        let total_w = ui.available_width();
        let tree_w = 228.0_f32;
        let tree_inner_w = tree_w - 16.0;
        let editor_w = (total_w - tree_w - 16.0).max(340.0);

        ui.horizontal_top(|ui| {
            // Left: 25-Section Inheritance Tree (explicit vertical layout inside Frame!)
            Frame::new()
                .fill(theme::bg_surface_1())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(tree_inner_w);
                        ui.set_max_width(tree_inner_w);
                        ui.label(
                            RichText::new(format!(
                                "SECTIONS ({})",
                                snap.truekeys.sections.len()
                            ))
                            .font(theme::font_semibold(10.0))
                            .color(theme::text_muted()),
                        );
                        ui.add_space(4.0);
                        ScrollArea::vertical()
                            .id_salt("tk_expert_sections_scroll")
                            .max_height(520.0)
                            .show(ui, |ui| {
                                let row_w = (tree_inner_w - 10.0).max(140.0);
                                for sec in &snap.truekeys.sections {
                                    let active = self.expert_selected_section == sec.name;
                                    let has_gen = sec.entries.iter().any(|e| e.in_generated_block);
                                    let row_sz = Vec2::new(row_w, 30.0);
                                    let (rect, resp) =
                                        ui.allocate_exact_size(row_sz, Sense::click());
                                    resp.widget_info(|| {
                                        egui::WidgetInfo::selected(
                                            egui::Role::Tab,
                                            true,
                                            active,
                                            &sec.name,
                                        )
                                    });
                                    if resp.hovered() {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    if resp.clicked() {
                                        self.expert_selected_section = sec.name.clone();
                                        self.expert_editing_line = None;
                                    }
                                    let p = ui.painter();
                                    let bg = if active {
                                        theme::with_alpha(theme::accent_pink(), 38)
                                    } else if resp.hovered() {
                                        theme::bg_surface_2()
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    p.rect_filled(rect, CornerRadius::same(6), bg);
                                    if active {
                                        p.rect_stroke(
                                            rect,
                                            CornerRadius::same(6),
                                            Stroke::new(
                                                1.0,
                                                theme::with_alpha(theme::accent_pink(), 130),
                                            ),
                                            StrokeKind::Inside,
                                        );
                                    }
                                    let label = match sec.parent.as_deref() {
                                        Some("-") => format!("[{} : -]", sec.name),
                                        Some(par) => format!("[{} : {}]", sec.name, par),
                                        None => format!("[{}]", sec.name),
                                    };
                                    p.text(
                                        Pos2::new(rect.left() + 8.0, rect.center().y),
                                        Align2::LEFT_CENTER,
                                        label,
                                        theme::font_mono(11.0),
                                        if active {
                                            theme::text_primary()
                                        } else if sec.parent.as_deref() == Some("-") {
                                            theme::accent_gold()
                                        } else {
                                            theme::text_secondary()
                                        },
                                    );
                                    let tag = if has_gen {
                                        format!("gen {}", sec.entries.len())
                                    } else {
                                        sec.entries.len().to_string()
                                    };
                                    p.text(
                                        Pos2::new(rect.right() - 6.0, rect.center().y),
                                        Align2::RIGHT_CENTER,
                                        tag,
                                        theme::font_mono(10.0),
                                        if has_gen {
                                            theme::accent_violet()
                                        } else {
                                            theme::text_muted()
                                        },
                                    );
                                    ui.add_space(2.0);
                                }
                            });
                    });
                });

            ui.add_space(6.0);

            // Right: Selected Section AST Editor
            if let Some(sec) = snap
                .truekeys
                .sections
                .iter()
                .find(|s| s.name == self.expert_selected_section)
                .cloned()
            {
                ui.vertical(|ui| {
                    ui.set_width(editor_w);
                    ui.set_max_width(editor_w);

                    // Section header + inheritance pill + filter + protected unlock
                    widgets::surface_card(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("[{}]", sec.name))
                                    .font(theme::font_mono(15.0))
                                    .color(theme::text_primary()),
                            );
                            match sec.parent.as_deref() {
                                Some("-") => widgets::pill_badge(
                                    ui,
                                    "Isolated Layer (: -)",
                                    BadgeTone::Gold,
                                ),
                                Some(par) => widgets::pill_badge(
                                    ui,
                                    &format!("Inherits : {par}"),
                                    BadgeTone::Teal,
                                ),
                                None => widgets::pill_badge(ui, "Root Section", BadgeTone::Neutral),
                            }
                            if sec.entries.iter().any(|e| e.in_generated_block) {
                                widgets::pill_badge(
                                    ui,
                                    "# >>> generated block",
                                    BadgeTone::Violet,
                                );
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.checkbox(
                                    &mut self.expert_unlock_protected,
                                    "Unlock protected / generated lines",
                                );
                            });
                        });

                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                TextEdit::singleline(&mut self.expert_search)
                                    .desired_width(240.0)
                                    .hint_text("Filter keys or action tokens in this section..."),
                            );
                            let action_cnt = snap
                                .truekeys
                                .action_names_count
                                .max(self.lazy_action_names.len());
                            let picker_lbl = if self.expert_show_action_picker {
                                "Hide Action Dictionary".to_string()
                            } else if action_cnt > 0 {
                                format!("Browse {action_cnt} INPUT_* Names")
                            } else {
                                "Browse INPUT_* Names".to_string()
                            };
                            if widgets::accent_button(ui, &picker_lbl, BadgeTone::Teal).clicked() {
                                self.expert_show_action_picker = !self.expert_show_action_picker;
                                if self.expert_show_action_picker {
                                    self.request_action_names_if_needed(state);
                                } else {
                                    self.release_action_names();
                                }
                            }
                        });

                        // Inline Add Entry Form + DSL Syntax Chips
                        if can_edit {
                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("Add Line:")
                                        .font(theme::font_semibold(11.5))
                                        .color(theme::text_secondary()),
                                );
                                ui.add(
                                    TextEdit::singleline(&mut self.expert_add_key)
                                        .desired_width(110.0)
                                        .hint_text("Key (e.g. G)"),
                                );
                                if widgets::secondary_button(ui, "Capture").clicked() {
                                    self.open_capture(
                                        CaptureTarget::TrueKeysExpertAdd,
                                        CaptureRequest {
                                            title: format!("Capture Key for [{}]", sec.name),
                                            subtitle: "TrueKeys Expert Mode".to_string(),
                                            mode: CaptureMode::SingleKey,
                                            dialect: KeyDialect::TrueKeys,
                                            current_value: self.expert_add_key.clone(),
                                            allow_unbind: false,
                                            allow_auto: false,
                                            action_id: None,
                                            bindings_slot: None,
                                        },
                                        state,
                                    );
                                }
                                ui.label("=");
                                ui.add(
                                    TextEdit::singleline(&mut self.expert_add_value)
                                        .desired_width(230.0)
                                        .hint_text("Value (e.g. tap:JUMP hold:pad:A)"),
                                );
                                let can_add = !self.expert_add_key.trim().is_empty()
                                    && !self.expert_add_value.trim().is_empty();
                                if ui
                                    .add_enabled(
                                        can_add,
                                        egui::Button::new(
                                            RichText::new("+ Stage Add")
                                                .font(theme::font_semibold(11.5))
                                                .color(theme::accent_mint()),
                                        )
                                        .fill(BadgeTone::Mint.fill())
                                        .stroke(Stroke::new(1.0, BadgeTone::Mint.border()))
                                        .corner_radius(CornerRadius::same(6)),
                                    )
                                    .clicked()
                                {
                                    self.tk_draft.expert_adds.push((
                                        sec.name.clone(),
                                        self.expert_add_key.trim().to_string(),
                                        self.expert_add_value.trim().to_string(),
                                    ));
                                    self.expert_add_key.clear();
                                    self.expert_add_value.clear();
                                    self.sync_dirty(state);
                                }
                            });

                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("DSL Chips:")
                                        .font(theme::font_semibold(10.5))
                                        .color(theme::text_muted()),
                                );
                                for &chip in DSL_CHIPS {
                                    if widgets::keycap_chip(ui, chip, Some(theme::accent_violet()))
                                        .clicked()
                                    {
                                        let target_buf = if self.expert_editing_line.is_some() {
                                            &mut self.expert_edit_value
                                        } else {
                                            &mut self.expert_add_value
                                        };
                                        if !target_buf.is_empty() && !target_buf.ends_with(' ') {
                                            target_buf.push(' ');
                                        }
                                        target_buf.push_str(chip);
                                    }
                                }
                            });
                        }

                        // `truekeys-names-1.txt` Lazy-Loaded Action Autocomplete Dictionary
                        if self.expert_show_action_picker {
                            ui.add_space(8.0);
                            Frame::new()
                                .fill(theme::bg_surface_2())
                                .stroke(Stroke::new(1.0, theme::border_strong()))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    let loaded_actions = if !self.lazy_action_names.is_empty() {
                                        self.lazy_action_names.as_slice()
                                    } else {
                                        snap.truekeys.action_names.as_slice()
                                    };
                                    let header_count = loaded_actions
                                        .len()
                                        .max(snap.truekeys.action_names_count);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "truekeys-names-1.txt ({header_count} actions)",
                                            ))
                                            .font(theme::font_semibold(11.5))
                                            .color(theme::accent_teal()),
                                        );
                                        ui.add(
                                            TextEdit::singleline(&mut self.expert_action_query)
                                                .desired_width(240.0)
                                                .hint_text("Type e.g. JUMP, VEH_HORN, MAP..."),
                                        );
                                    });
                                    ui.add_space(6.0);
                                    if self.action_names_loading && loaded_actions.is_empty() {
                                        widgets::loading_spinner_row(
                                            ui,
                                            "Loading bin\\truekeys-names-1.txt...",
                                        );
                                    } else {
                                        let aq = self.expert_action_query.trim().to_ascii_lowercase();
                                        ui.horizontal_wrapped(|ui| {
                                            let mut shown = 0usize;
                                            for act in loaded_actions {
                                                if !aq.is_empty()
                                                    && !act.action.to_ascii_lowercase().contains(&aq)
                                                    && !act.full_name.to_ascii_lowercase().contains(&aq)
                                                {
                                                    continue;
                                                }
                                                let hi = if act.mapped {
                                                    Some(theme::accent_teal())
                                                } else {
                                                    None
                                                };
                                                if widgets::keycap_chip(ui, &act.action, hi)
                                                    .on_hover_text(format!(
                                                        "{} ({}){}",
                                                        act.full_name,
                                                        act.id_hex,
                                                        if act.mapped { " · Mapped" } else { "" }
                                                    ))
                                                    .clicked()
                                                {
                                                    let target_buf =
                                                        if self.expert_editing_line.is_some() {
                                                            &mut self.expert_edit_value
                                                        } else {
                                                            &mut self.expert_add_value
                                                        };
                                                    if !target_buf.is_empty()
                                                        && !target_buf.ends_with(' ')
                                                        && !target_buf.ends_with(':')
                                                    {
                                                        target_buf.push(' ');
                                                    }
                                                    target_buf.push_str(&act.action);
                                                }
                                                shown += 1;
                                                if shown >= 28 {
                                                    break;
                                                }
                                            }
                                            if shown == 0 {
                                                ui.label(
                                                    RichText::new("No matching INPUT_* action names.")
                                                        .font(theme::font_body(11.5))
                                                        .color(theme::text_muted()),
                                                );
                                            }
                                        });
                                    }
                                });
                        }
                    });

                    ui.add_space(6.0);

                    // Staged adds preview for this section
                    let mut remove_add_idx: Option<usize> = None;
                    for (idx, (s_name, k, v)) in self.tk_draft.expert_adds.iter().enumerate() {
                        if s_name != &sec.name {
                            continue;
                        }
                        Frame::new()
                            .fill(BadgeTone::Mint.fill())
                            .stroke(Stroke::new(1.0, BadgeTone::Mint.border()))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    widgets::pill_badge(ui, "NEW", BadgeTone::Mint);
                                    ui.label(
                                        RichText::new(format!("{k} = {v}"))
                                            .font(theme::font_mono(12.0))
                                            .color(theme::text_primary()),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if widgets::ghost_button(ui, "Remove").clicked() {
                                            remove_add_idx = Some(idx);
                                        }
                                    });
                                });
                            });
                        ui.add_space(3.0);
                    }
                    if let Some(i) = remove_add_idx {
                        self.tk_draft.expert_adds.remove(i);
                        self.sync_dirty(state);
                    }

                    // Existing section entries
                    let eq = self.expert_search.trim().to_ascii_lowercase();
                    for entry in &sec.entries {
                        let staged_upd = self.tk_draft.expert_updates.get(&entry.line_index).cloned();
                        let staged_del = self.tk_draft.expert_deletes.contains_key(&entry.line_index);
                        let eff_key = staged_upd
                            .as_ref()
                            .map(|(k, _, _, _)| k.as_str())
                            .unwrap_or(&entry.key);
                        let eff_val = staged_upd
                            .as_ref()
                            .map(|(_, v, _, _)| v.as_str())
                            .unwrap_or(&entry.value);

                        if !eq.is_empty()
                            && !eff_key.to_ascii_lowercase().contains(&eq)
                            && !eff_val.to_ascii_lowercase().contains(&eq)
                        {
                            continue;
                        }

                        let protected = entry.in_generated_block || entry.is_synthetic_key;
                        let line_editable = can_edit && (!protected || self.expert_unlock_protected);
                        let is_editing = self.expert_editing_line == Some(entry.line_index);

                        let border = if staged_del {
                            theme::accent_crimson()
                        } else if staged_upd.is_some() {
                            theme::accent_gold()
                        } else {
                            theme::border_subtle()
                        };

                        Frame::new()
                            .fill(theme::bg_surface_1())
                            .stroke(Stroke::new(1.0, border))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                if is_editing {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(format!("L{}", entry.line_index + 1))
                                                .font(theme::font_mono(10.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.add(
                                            TextEdit::singleline(&mut self.expert_edit_key)
                                                .desired_width(105.0),
                                        );
                                        if widgets::secondary_button(ui, "Cap").clicked() {
                                            self.open_capture(
                                                CaptureTarget::TrueKeysExpertEdit,
                                                CaptureRequest {
                                                    title: format!(
                                                        "Capture Key for Line {}",
                                                        entry.line_index + 1
                                                    ),
                                                    subtitle: format!("TrueKeys [{}]", sec.name),
                                                    mode: CaptureMode::SingleKey,
                                                    dialect: KeyDialect::TrueKeys,
                                                    current_value: self.expert_edit_key.clone(),
                                                    allow_unbind: false,
                                                    allow_auto: false,
                                                    action_id: None,
                                                    bindings_slot: None,
                                                },
                                                state,
                                            );
                                        }
                                        ui.label("=");
                                        ui.add(
                                            TextEdit::singleline(&mut self.expert_edit_value)
                                                .desired_width(260.0),
                                        );
                                        if widgets::accent_button(ui, "Apply", BadgeTone::Mint)
                                            .clicked()
                                        {
                                            let k = self.expert_edit_key.trim().to_string();
                                            let v = self.expert_edit_value.trim().to_string();
                                            if !k.is_empty() {
                                                self.tk_draft.expert_updates.insert(
                                                    entry.line_index,
                                                    (
                                                        k,
                                                        v,
                                                        entry.is_synthetic_key,
                                                        entry.in_generated_block,
                                                    ),
                                                );
                                                self.tk_draft
                                                    .expert_deletes
                                                    .remove(&entry.line_index);
                                                self.expert_editing_line = None;
                                                self.sync_dirty(state);
                                            }
                                        }
                                        if widgets::ghost_button(ui, "Cancel").clicked() {
                                            self.expert_editing_line = None;
                                        }
                                    });
                                } else {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(format!("L{:>3}", entry.line_index + 1))
                                                .font(theme::font_mono(10.5))
                                                .color(theme::text_muted()),
                                        );
                                        widgets::pill_badge(
                                            ui,
                                            eff_key,
                                            if entry.is_synthetic_key {
                                                BadgeTone::Violet
                                            } else {
                                                BadgeTone::Teal
                                            },
                                        );
                                        ui.label(
                                            RichText::new("=")
                                                .font(theme::font_mono(11.5))
                                                .color(theme::text_muted()),
                                        );

                                        // Colorized DSL tokens
                                        for tok in eff_val.split_whitespace() {
                                            let col = if tok.starts_with("tap:")
                                                || tok.starts_with("short:")
                                                || tok.starts_with("hold:")
                                                || tok.starts_with("toggle:")
                                            {
                                                theme::accent_pink()
                                            } else if tok.starts_with("key:")
                                                || tok.starts_with("pad:")
                                                || tok.starts_with("weapon:")
                                                || tok.starts_with("layer:")
                                            {
                                                theme::accent_teal()
                                            } else if tok.starts_with('@') {
                                                theme::accent_gold()
                                            } else {
                                                theme::text_primary()
                                            };
                                            ui.label(
                                                RichText::new(tok)
                                                    .font(theme::font_mono(11.5))
                                                    .color(if staged_del {
                                                        theme::text_muted()
                                                    } else {
                                                        col
                                                    }),
                                            );
                                        }

                                        if entry.in_generated_block {
                                            widgets::pill_badge(
                                                ui,
                                                "# >>> generated",
                                                BadgeTone::Violet,
                                            );
                                        }
                                        if entry.is_synthetic_key {
                                            widgets::pill_badge(ui, "Synthetic", BadgeTone::Gold);
                                        }
                                        if staged_del {
                                            widgets::pill_badge(ui, "DELETED", BadgeTone::Crimson);
                                        } else if staged_upd.is_some() {
                                            widgets::pill_badge(ui, "EDITED", BadgeTone::Gold);
                                        }

                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if staged_upd.is_some() || staged_del {
                                                    if widgets::ghost_button(ui, "Undo").clicked() {
                                                        self.tk_draft
                                                            .expert_updates
                                                            .remove(&entry.line_index);
                                                        self.tk_draft
                                                            .expert_deletes
                                                            .remove(&entry.line_index);
                                                        self.sync_dirty(state);
                                                    }
                                                } else if line_editable {
                                                    if widgets::ghost_button(ui, "Del").clicked() {
                                                        self.tk_draft.expert_deletes.insert(
                                                            entry.line_index,
                                                            (
                                                                entry.is_synthetic_key,
                                                                entry.in_generated_block,
                                                            ),
                                                        );
                                                        self.sync_dirty(state);
                                                    }
                                                    if widgets::ghost_button(ui, "Edit").clicked() {
                                                        self.expert_editing_line =
                                                            Some(entry.line_index);
                                                        self.expert_edit_key = eff_key.to_string();
                                                        self.expert_edit_value =
                                                            eff_val.to_string();
                                                    }
                                                }
                                            },
                                        );
                                    });
                                }
                            });
                        ui.add_space(3.0);
                    }
                });
            }
        });
    }

    // ========================================================================
    // TAB 2: HUSTLER BUILT-IN (`bindings.ini`)
    // ========================================================================

    fn render_bindings_tab(
        &mut self,
        ui: &mut Ui,
        snap: &ControlsSnapshot,
        state: &mut SharedAppState,
    ) {
        let game_running = state.is_game_running();
        let can_edit_live = self.can_edit_bindings_live(snap, game_running);
        let b_path = if snap.bindings.path.is_empty() {
            "bindings.ini"
        } else {
            snap.bindings.path.as_str()
        };

        if !snap.bindings.enabled {
            let body = format!(
                "{b_path} currently has Enabled = 0 (Standby while TrueKeys is active). You can still pre-configure options & slots here, or switch the active engine."
            );
            if widgets::callout_banner(
                ui,
                BadgeTone::Gold,
                "Hustler Built-In KBM in Standby",
                &body,
                if game_running {
                    None
                } else {
                    Some("Switch to Hustler Built-In")
                },
            ) {
                self.confirm_switch_engine = Some("hustler".to_string());
            }
            ui.add_space(8.0);
        }

        // Toolbar
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.bindings_search)
                    .desired_width(240.0)
                    .hint_text("Search bindings.ini options or 40 slots..."),
            );
            widgets::pill_badge(ui, b_path, BadgeTone::Neutral);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !game_running,
                        egui::Button::new(
                            RichText::new("Reset to DEFAULT_BINDINGS_INI")
                                .font(theme::font_semibold(11.5))
                                .color(if game_running {
                                    theme::text_muted()
                                } else {
                                    theme::accent_coral()
                                }),
                        )
                        .fill(theme::bg_surface_2())
                        .stroke(Stroke::new(1.0, theme::border_strong()))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    state.rpc.call(
                        "ctrl:reset",
                        "controls:reset_controls",
                        json!({ "target": "bindings_default" }),
                    );
                }
            });
        });
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            for &(filt, lbl) in BindingsFilter::ALL {
                let active = self.bindings_filter == filt;
                let btn = egui::Button::new(
                    RichText::new(lbl)
                        .font(theme::font_semibold(11.5))
                        .color(if active {
                            theme::text_primary()
                        } else {
                            theme::text_secondary()
                        }),
                )
                .fill(if active {
                    theme::with_alpha(theme::accent_pink(), 48)
                } else {
                    theme::bg_surface_2()
                })
                .stroke(Stroke::new(
                    1.0,
                    if active {
                        theme::with_alpha(theme::accent_pink(), 150)
                    } else {
                        theme::border_subtle()
                    },
                ))
                .corner_radius(CornerRadius::same(7));
                if ui.add(btn).clicked() {
                    self.bindings_filter = filt;
                }
            }
        });
        ui.add_space(10.0);

        let q = self.bindings_search.trim().to_ascii_lowercase();
        let mut dirty_changed = false;

        // 15 Options Card
        if matches!(self.bindings_filter, BindingsFilter::All | BindingsFilter::Options) {
            widgets::surface_card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                widgets::section_header(
                    ui,
                    "Built-In KBM Options (15)",
                    Some("4 options require restart; 11 options hot-reload when built-in KBM was active at boot."),
                );
                ui.add_space(8.0);

                for opt in BINDINGS_OPTIONS {
                    if !q.is_empty()
                        && !opt.key.to_ascii_lowercase().contains(&q)
                        && !opt.label.to_ascii_lowercase().contains(&q)
                        && !opt.about.to_ascii_lowercase().contains(&q)
                    {
                        continue;
                    }
                    let restart_only =
                        opt.restart_required || RESTART_ONLY_KEYS.contains(&opt.key);
                    let editable = if restart_only {
                        !game_running
                    } else {
                        can_edit_live
                    };
                    let orig = snap
                        .bindings
                        .options
                        .get(opt.key)
                        .map(|s| s.as_str())
                        .unwrap_or(opt.default_value);
                    let cur = self
                        .bindings_draft
                        .options
                        .get(opt.key)
                        .map(|s| s.as_str())
                        .unwrap_or(orig)
                        .to_string();
                    let is_dirty = self.bindings_draft.options.contains_key(opt.key);
                    let mut next: Option<String> = None;

                    let opt_left_w = (ui.available_width() - 196.0).max(200.0);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(opt_left_w);
                            ui.set_max_width(opt_left_w);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(opt.label)
                                        .font(theme::font_semibold(12.5))
                                        .color(theme::text_primary()),
                                );
                                ui.label(
                                    RichText::new(opt.key)
                                        .font(theme::font_mono(10.5))
                                        .color(theme::text_muted()),
                                );
                                if restart_only {
                                    widgets::pill_badge(ui, "Restart Required", BadgeTone::Gold);
                                } else {
                                    widgets::pill_badge(ui, "Live Reload", BadgeTone::Teal);
                                }
                                if is_dirty {
                                    widgets::pill_badge(ui, "EDITED", BadgeTone::Pink);
                                }
                            });
                            ui.label(
                                RichText::new(opt.about)
                                    .font(theme::font_body(11.5))
                                    .color(theme::text_muted()),
                            );
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if is_dirty && widgets::ghost_button(ui, "Undo").clicked() {
                                next = Some(orig.to_string());
                            }
                            match opt.kind {
                                "bool" => {
                                    let mut on = matches!(
                                        cur.trim().to_ascii_lowercase().as_str(),
                                        "1" | "true" | "on"
                                    );
                                    if widgets::toggle_switch(ui, &mut on, editable).changed() {
                                        next = Some(if on { "1" } else { "0" }.to_string());
                                    }
                                }
                                "enum" => {
                                    let mut sel = cur.clone();
                                    ui.add_enabled_ui(editable, |ui| {
                                        ComboBox::from_id_salt(("hustler_opt", opt.key))
                                            .selected_text(&sel)
                                            .width(126.0)
                                            .show_ui(ui, |ui| {
                                                for &c in opt.choices {
                                                    if ui
                                                        .selectable_value(&mut sel, c.to_string(), c)
                                                        .changed()
                                                    {
                                                        next = Some(c.to_string());
                                                    }
                                                }
                                            });
                                    });
                                }
                                "float" => {
                                    let mut v = cur.parse::<f64>().unwrap_or_else(|_| {
                                        opt.default_value.parse::<f64>().unwrap_or(0.1)
                                    });
                                    let min = opt.min.unwrap_or(0.0);
                                    let max = opt.max.unwrap_or(1.0);
                                    let speed = if max <= 0.05 { 0.0001 } else { 0.005 };
                                    ui.add_enabled_ui(editable, |ui| {
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut v)
                                                    .range(min..=max)
                                                    .speed(speed)
                                                    .max_decimals(5),
                                            )
                                            .changed()
                                        {
                                            next = Some(format!("{v:.5}")
                                                .trim_end_matches('0')
                                                .trim_end_matches('.')
                                                .to_string());
                                        }
                                    });
                                }
                                _ => {
                                    let mut v = cur.parse::<u32>().unwrap_or(0);
                                    let max = opt.max.unwrap_or(5000.0) as u32;
                                    ui.add_enabled_ui(editable, |ui| {
                                        if ui
                                            .add(egui::DragValue::new(&mut v).range(0..=max))
                                            .changed()
                                        {
                                            next = Some(v.to_string());
                                        }
                                    });
                                }
                            }
                        });
                    });

                    if let Some(nv) = next {
                        if nv == orig {
                            self.bindings_draft.options.remove(opt.key);
                        } else {
                            self.bindings_draft.options.insert(opt.key.to_string(), nv);
                        }
                        dirty_changed = true;
                    }
                    ui.separator();
                }
            });
            ui.add_space(10.0);
        }

        // 40 Control Slots Card
        if self.bindings_filter != BindingsFilter::Options {
            let slot_cat = self.bindings_filter.slot_category();
            widgets::surface_card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                widgets::section_header(
                    ui,
                    "Control Slots (40)",
                    Some("Multi-key slots accept comma-separated bindings; F5-F10 are reserved program keys."),
                );
                ui.add_space(8.0);

                for slot in BINDINGS_SLOTS {
                    if let Some(sc) = slot_cat {
                        if slot.category != sc {
                            continue;
                        }
                    }
                    let cur = self.effective_bindings_slot(snap, slot.key);
                    if !q.is_empty() {
                        let hay = format!("{} {} {} {}", slot.key, slot.label, slot.about, cur)
                            .to_ascii_lowercase();
                        if !hay.contains(&q) {
                            continue;
                        }
                    }
                    let is_dirty = self.bindings_draft.slots.contains_key(slot.key);
                    let slot_left_w = (ui.available_width() - 260.0).max(200.0);

                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(slot_left_w);
                            ui.set_max_width(slot_left_w);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(slot.label)
                                        .font(theme::font_semibold(12.5))
                                        .color(theme::text_primary()),
                                );
                                ui.label(
                                    RichText::new(slot.key)
                                        .font(theme::font_mono(10.5))
                                        .color(theme::text_muted()),
                                );
                                if slot.multi_key {
                                    widgets::pill_badge(ui, "Multi-Key", BadgeTone::Neutral);
                                }
                                if is_dirty {
                                    widgets::pill_badge(ui, "EDITED", BadgeTone::Gold);
                                }
                            });
                            ui.label(
                                RichText::new(slot.about)
                                    .font(theme::font_body(11.5))
                                    .color(theme::text_muted()),
                            );
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if is_dirty && widgets::ghost_button(ui, "Undo").clicked() {
                                self.bindings_draft.slots.remove(slot.key);
                                dirty_changed = true;
                            }

                            if slot.multi_key {
                                if ui
                                    .add_enabled(
                                        can_edit_live,
                                        egui::Button::new(
                                            RichText::new("+ Bind")
                                                .font(theme::font_semibold(11.5))
                                                .color(theme::accent_pink()),
                                        )
                                        .fill(BadgeTone::Pink.fill())
                                        .stroke(Stroke::new(1.0, BadgeTone::Pink.border()))
                                        .corner_radius(CornerRadius::same(6)),
                                    )
                                    .clicked()
                                {
                                    self.open_capture(
                                        CaptureTarget::BindingsSlotAddKey(slot.key.to_string()),
                                        CaptureRequest {
                                            title: format!("Add Key: {}", slot.label),
                                            subtitle: format!("{b_path} · {}", slot.key),
                                            mode: CaptureMode::SingleKey,
                                            dialect: KeyDialect::Hustler,
                                            current_value: cur.clone(),
                                            allow_unbind: false,
                                            allow_auto: false,
                                            action_id: None,
                                            bindings_slot: Some(slot.key.to_string()),
                                        },
                                        state,
                                    );
                                }

                                let keys = split_hustler_keys(&cur);
                                if keys.is_empty() {
                                    widgets::pill_badge(ui, "none", BadgeTone::Muted);
                                } else {
                                    let mut remove_idx: Option<usize> = None;
                                    for (idx, k) in keys.iter().enumerate().rev() {
                                        let lbl = if can_edit_live {
                                            format!("{k} x")
                                        } else {
                                            k.clone()
                                        };
                                        if widgets::keycap_chip(ui, &lbl, Some(theme::accent_teal()))
                                            .on_hover_text(if can_edit_live {
                                                "Click to remove this key from the slot"
                                            } else {
                                                "Locked while game is running"
                                            })
                                            .clicked()
                                            && can_edit_live
                                        {
                                            remove_idx = Some(idx);
                                        }
                                    }
                                    if let Some(ri) = remove_idx {
                                        let mut updated = keys;
                                        updated.remove(ri);
                                        let joined = if updated.is_empty() {
                                            "none".to_string()
                                        } else {
                                            updated.join(", ")
                                        };
                                        self.set_bindings_slot(snap, slot.key, joined);
                                        dirty_changed = true;
                                    }
                                }
                            } else {
                                let disp = if cur.eq_ignore_ascii_case("none") || cur.is_empty() {
                                    "Unbound".to_string()
                                } else {
                                    cur.clone()
                                };
                                if ui
                                    .add_enabled(
                                        can_edit_live,
                                        egui::Button::new(
                                            RichText::new(&disp)
                                                .font(theme::font_mono(12.0))
                                                .color(theme::accent_teal()),
                                        )
                                        .fill(theme::with_alpha(theme::accent_teal(), 30))
                                        .stroke(Stroke::new(
                                            1.0,
                                            theme::with_alpha(theme::accent_teal(), 120),
                                        ))
                                        .corner_radius(CornerRadius::same(6))
                                        .min_size(Vec2::new(82.0, 26.0)),
                                    )
                                    .clicked()
                                {
                                    self.open_capture(
                                        CaptureTarget::BindingsSlotSingle(slot.key.to_string()),
                                        CaptureRequest {
                                            title: format!("Bind: {}", slot.label),
                                            subtitle: format!("{b_path} · {}", slot.key),
                                            mode: CaptureMode::SingleKey,
                                            dialect: KeyDialect::Hustler,
                                            current_value: cur.clone(),
                                            allow_unbind: true,
                                            allow_auto: false,
                                            action_id: None,
                                            bindings_slot: Some(slot.key.to_string()),
                                        },
                                        state,
                                    );
                                }
                            }
                        });
                    });
                    ui.separator();
                }
            });
        }

        if dirty_changed {
            self.sync_dirty(state);
        }
    }

    // ========================================================================
    // TAB 3: CONTROLLER & DUALSENSE
    // ========================================================================

    fn render_dualsense_tab(
        &mut self,
        ui: &mut Ui,
        snap: &ControlsSnapshot,
        state: &mut SharedAppState,
    ) {
        let game_running = state.is_game_running();
        let editable = !game_running;
        let mut dirty_changed = false;

        if game_running {
            widgets::callout_banner(
                ui,
                BadgeTone::Gold,
                "DualSense & Direct-Launch Env Settings Locked",
                "settings.ini and LARP_* launch environment overrides apply on launch and cannot be modified while the game is running.",
                None,
            );
            ui.add_space(8.0);
        }

        // Card 1: 4 per-console settings.ini `ds_*` keys
        widgets::accent_card(ui, theme::accent_teal(), |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let tier_badge = format!("settings.ini · {}", state.console_tier.display_name());
                widgets::section_header(
                    ui,
                    "DualSense Hardware Settings (settings.ini)",
                    Some("Persisted inside [picture] for the active Xbox Series X/S profile."),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    widgets::pill_badge(ui, &tier_badge, BadgeTone::Teal);
                    if !snap.dualsense.settings_ini_path.is_empty() {
                        widgets::pill_badge(
                            ui,
                            &snap.dualsense.settings_ini_path,
                            BadgeTone::Neutral,
                        );
                    }
                });
            });
            ui.add_space(10.0);

            let ds_rows: &[(&str, &str, &str, &[&str])] = &[
                (
                    "ds_speed_limiter",
                    "Adaptive Trigger Speed Limiter",
                    "Adds progressive right-trigger resistance when approaching vehicle speed limits.",
                    &["default", "off", "on"],
                ),
                (
                    "ds_haptics_gain",
                    "DualSense Haptics Gain",
                    "Adjusts DualSense voice-coil haptic intensity in decibels.",
                    DS_HAPTICS_GAINS,
                ),
                (
                    "ds_speaker",
                    "Controller Speaker Output",
                    "Routes controller speaker channels to pad only, both speakers, or off.",
                    &["default", "off", "pad", "both"],
                ),
                (
                    "ds_police_radio",
                    "Police Radio through Controller Speaker",
                    "Plays dispatch audio over the DualSense built-in speaker.",
                    &["default", "off", "on"],
                ),
            ];

            for &(key, label, about, choices) in ds_rows {
                let orig = snap
                    .dualsense
                    .settings
                    .get(key)
                    .map(|s| s.as_str())
                    .unwrap_or("default");
                let cur = self
                    .dualsense_draft
                    .settings
                    .get(key)
                    .map(|s| s.as_str())
                    .unwrap_or(orig)
                    .to_string();
                let is_dirty = self.dualsense_draft.settings.contains_key(key);
                let ds_left_w = (ui.available_width() - 168.0).max(220.0);

                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(ds_left_w);
                        ui.set_max_width(ds_left_w);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(label)
                                    .font(theme::font_semibold(12.5))
                                    .color(theme::text_primary()),
                            );
                            ui.label(
                                RichText::new(key)
                                    .font(theme::font_mono(10.5))
                                    .color(theme::text_muted()),
                            );
                            if is_dirty {
                                widgets::pill_badge(ui, "EDITED", BadgeTone::Gold);
                            }
                        });
                        ui.label(
                            RichText::new(about)
                                .font(theme::font_body(11.5))
                                .color(theme::text_muted()),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut sel = cur.clone();
                        ui.add_enabled_ui(editable, |ui| {
                            ComboBox::from_id_salt(("ds_set", key))
                                .selected_text(&sel)
                                .width(136.0)
                                .show_ui(ui, |ui| {
                                    for &c in choices {
                                        if ui.selectable_value(&mut sel, c.to_string(), c).changed()
                                        {
                                            if c == orig {
                                                self.dualsense_draft.settings.remove(key);
                                            } else {
                                                self.dualsense_draft
                                                    .settings
                                                    .insert(key.to_string(), c.to_string());
                                            }
                                            dirty_changed = true;
                                        }
                                    }
                                });
                        });
                    });
                });
                ui.separator();
            }
        });

        ui.add_space(10.0);

        // Card 2: Direct-Launch LARP_* DualSense, Prompts, Mouse & Menu Env Overrides
        widgets::accent_card(ui, theme::accent_pink(), |ui| {
            ui.set_min_width(ui.available_width());
            widgets::section_header(
                ui,
                "Direct-Launch DualSense, Prompts & Input Environment (LARP_*)",
                Some("Stored in .launcher/launcher-prefs.json and injected automatically when launching via this launcher."),
            );
            ui.add_space(10.0);

            // Visual LARP_DS_LIGHTBAR Color Swatch Picker
            let cur_lightbar = self.effective_env(snap, "LARP_DS_LIGHTBAR");
            let orig_lightbar = snap
                .dualsense
                .env_overrides
                .get("LARP_DS_LIGHTBAR")
                .map(|s| s.as_str())
                .unwrap_or("");
            Frame::new()
                .fill(theme::bg_surface_2())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("DualSense Lightbar Color")
                                .font(theme::font_semibold(13.0))
                                .color(theme::text_primary()),
                        );
                        ui.label(
                            RichText::new("LARP_DS_LIGHTBAR")
                                .font(theme::font_mono(10.5))
                                .color(theme::text_muted()),
                        );
                        if !cur_lightbar.is_empty() {
                            widgets::pill_badge(ui, &cur_lightbar, BadgeTone::Pink);
                        } else {
                            widgets::pill_badge(ui, "Default (Game Controlled)", BadgeTone::Neutral);
                        }
                    });
                    ui.add_space(8.0);

                    ui.horizontal_wrapped(|ui| {
                        for &(lbl, val, swatch_col) in LIGHTBAR_SWATCHES {
                            let selected = cur_lightbar.eq_ignore_ascii_case(val);
                            let sz = Vec2::new(98.0, 30.0);
                            let sense = if editable {
                                Sense::click()
                            } else {
                                Sense::hover()
                            };
                            let (rect, resp) = ui.allocate_exact_size(sz, sense);
                            resp.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::RadioButton,
                                    editable,
                                    selected,
                                    format!("DualSense lightbar color {lbl}"),
                                )
                            });
                            if editable && resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if editable && resp.clicked() {
                                self.set_env_draft(snap, "LARP_DS_LIGHTBAR", val);
                                self.lightbar_hex_input = val.to_string();
                                dirty_changed = true;
                            }
                            let p = ui.painter();
                            p.rect_filled(
                                rect,
                                CornerRadius::same(8),
                                if selected {
                                    theme::with_alpha(theme::accent_pink(), 45)
                                } else {
                                    theme::bg_surface_1()
                                },
                            );
                            p.rect_stroke(
                                rect,
                                CornerRadius::same(8),
                                Stroke::new(
                                    if selected { 1.4 } else { 1.0 },
                                    if selected {
                                        theme::accent_pink()
                                    } else {
                                        theme::border_strong()
                                    },
                                ),
                                StrokeKind::Inside,
                            );
                            let text_x = if let Some(col) = swatch_col {
                                let c = Pos2::new(rect.left() + 14.0, rect.center().y);
                                p.circle_filled(c, 6.5, col);
                                p.circle_stroke(
                                    c,
                                    6.5,
                                    Stroke::new(1.0, Color32::from_white_alpha(90)),
                                );
                                rect.left() + 27.0
                            } else {
                                rect.left() + 12.0
                            };
                            p.text(
                                Pos2::new(text_x, rect.center().y),
                                Align2::LEFT_CENTER,
                                lbl,
                                theme::font_semibold(11.5),
                                if selected {
                                    theme::text_primary()
                                } else {
                                    theme::text_secondary()
                                },
                            );
                        }

                        // Custom #RRGGBB hex input + live preview swatch
                        ui.add_space(4.0);
                        if self.lightbar_hex_input.is_empty() && !cur_lightbar.is_empty() {
                            self.lightbar_hex_input = cur_lightbar.clone();
                        }
                        if let Some(parsed) = parse_lightbar_color(&self.lightbar_hex_input) {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                            ui.painter()
                                .rect_filled(r, CornerRadius::same(5), parsed);
                            ui.painter().rect_stroke(
                                r,
                                CornerRadius::same(5),
                                Stroke::new(1.0, theme::text_primary()),
                                StrokeKind::Inside,
                            );
                        }
                        let resp = ui.add_enabled(
                            editable,
                            TextEdit::singleline(&mut self.lightbar_hex_input)
                                .desired_width(96.0)
                                .hint_text("#RRGGBB"),
                        );
                        if resp.changed() {
                            let trimmed = self.lightbar_hex_input.trim().to_string();
                            if trimmed.is_empty()
                                || parse_lightbar_color(&trimmed).is_some()
                                || trimmed.eq_ignore_ascii_case("off")
                            {
                                self.set_env_draft(snap, "LARP_DS_LIGHTBAR", &trimmed);
                                dirty_changed = true;
                            }
                        }
                        if cur_lightbar != orig_lightbar
                            && widgets::ghost_button(ui, "Undo").clicked()
                        {
                            self.dualsense_draft.env_overrides.remove("LARP_DS_LIGHTBAR");
                            self.lightbar_hex_input = orig_lightbar.to_string();
                            dirty_changed = true;
                        }
                    });
                });

            ui.add_space(10.0);

            // Enum & Boolean Env Rows
            let env_enums: &[(&str, &str, &str, &[&str])] = &[
                (
                    "LARP_DUALSENSE",
                    "DualSense Native Support",
                    "Enable or disable native Sony DualSense HID bridge.",
                    &["default", "auto", "1", "native", "0", "off"],
                ),
                (
                    "LARP_DS_TRIGGERS",
                    "Adaptive Triggers Mode",
                    "auto / on (1) / off (0) / test (2) / demo (3).",
                    &["default", "auto", "1", "on", "0", "off", "2", "3"],
                ),
                (
                    "LARP_DS_HAPTICS",
                    "DualSense Audio Haptics",
                    "Enable or disable voice-coil audio-to-haptics bridge.",
                    &["default", "on", "off", "1", "0"],
                ),
                (
                    "LARP_DS_TOUCHPAD",
                    "Touchpad Mapping Mode",
                    "Map DualSense touchpad to View/Map, split left/right, or disable.",
                    &["default", "auto", "on", "split", "map", "off"],
                ),
                (
                    "LARP_PROMPTS",
                    "Global Button Prompt Icons",
                    "Override on-screen prompt icon family (auto, keys, xbox, playstation).",
                    &["default", "auto", "keys", "xbox", "playstation"],
                ),
                (
                    "LARP_DUALSENSE_BT",
                    "DualSense Bluetooth Mode",
                    "Force or disable Bluetooth HID feature report path.",
                    &["default", "1", "0"],
                ),
                (
                    "LARP_MOUSE_RAW_THREAD",
                    "Dedicated Raw Mouse Thread",
                    "Run raw WM_INPUT mouse polling on a dedicated high-priority thread.",
                    &["default", "1", "0"],
                ),
                (
                    "LARP_MOUSE_RAW_BATCH",
                    "Batch Raw Mouse Samples",
                    "Coalesce raw mouse deltas per frame.",
                    &["default", "1", "0"],
                ),
                (
                    "LARP_MENU_HOVER",
                    "Hustler Menu Hover Focus",
                    "Allow hovering menu items with the mouse cursor.",
                    &["default", "1", "0"],
                ),
                (
                    "LARP_MENU_TABS",
                    "Hustler Menu Tab Clicking",
                    "Allow clicking top menu tabs directly.",
                    &["default", "1", "0"],
                ),
                (
                    "LARP_MENU_SEE_THROUGH",
                    "See-Through Menu Background",
                    "Reduce menu backdrop opacity.",
                    &["default", "1", "0"],
                ),
                (
                    "LARP_NATIVE_PC_CONFIG",
                    "Native PC Config Mode",
                    "Expose additional native PC input config flags.",
                    &["default", "1", "0"],
                ),
            ];

            for &(env_key, label, about, choices) in env_enums {
                let cur = self.effective_env(snap, env_key);
                let shown = if cur.is_empty() {
                    "default".to_string()
                } else {
                    cur.clone()
                };
                let is_dirty = self.dualsense_draft.env_overrides.contains_key(env_key);
                let env_left_w = (ui.available_width() - 160.0).max(220.0);

                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(env_left_w);
                        ui.set_max_width(env_left_w);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(label)
                                    .font(theme::font_semibold(12.0))
                                    .color(theme::text_primary()),
                            );
                            ui.label(
                                RichText::new(env_key)
                                    .font(theme::font_mono(10.5))
                                    .color(theme::text_muted()),
                            );
                            if is_dirty {
                                widgets::pill_badge(ui, "EDITED", BadgeTone::Gold);
                            }
                        });
                        ui.label(
                            RichText::new(about)
                                .font(theme::font_body(11.0))
                                .color(theme::text_muted()),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut sel = shown;
                        ui.add_enabled_ui(editable, |ui| {
                            ComboBox::from_id_salt(("env_enum", env_key))
                                .selected_text(&sel)
                                .width(128.0)
                                .show_ui(ui, |ui| {
                                    for &c in choices {
                                        if ui.selectable_value(&mut sel, c.to_string(), c).changed()
                                        {
                                            let val = if c == "default" { "" } else { c };
                                            self.set_env_draft(snap, env_key, val);
                                            dirty_changed = true;
                                        }
                                    }
                                });
                        });
                    });
                });
                ui.separator();
            }

            // Numeric Env Overrides: Speaker Gain dB, BT Min Rate, BT Buffer
            let numeric_envs: &[(&str, &str, &str)] = &[
                (
                    "LARP_DS_SPEAKER_GAIN_DB",
                    "Speaker Gain Override (-24..+24 dB)",
                    "Leave empty for default",
                ),
                (
                    "LARP_DS_BT_MIN_RATE",
                    "Bluetooth Min Polling Rate (Hz)",
                    "Leave empty for default",
                ),
                (
                    "LARP_DS_BT_BUFFER",
                    "Bluetooth Output Buffer (8..127 ms)",
                    "Leave empty for default",
                ),
            ];
            for &(env_key, label, hint) in numeric_envs {
                let mut val = self.effective_env(snap, env_key);
                let is_dirty = self.dualsense_draft.env_overrides.contains_key(env_key);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(label)
                            .font(theme::font_semibold(12.0))
                            .color(theme::text_primary()),
                    );
                    ui.label(
                        RichText::new(env_key)
                            .font(theme::font_mono(10.5))
                            .color(theme::text_muted()),
                    );
                    if is_dirty {
                        widgets::pill_badge(ui, "EDITED", BadgeTone::Gold);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                editable,
                                TextEdit::singleline(&mut val)
                                    .desired_width(128.0)
                                    .hint_text(hint),
                            )
                            .changed()
                        {
                            self.set_env_draft(snap, env_key, val.trim());
                            dirty_changed = true;
                        }
                    });
                });
                ui.add_space(4.0);
            }
        });

        ui.add_space(10.0);

        // Card 3: Read-only Xbox binary save note
        let note = if snap.dualsense.in_game_profile_note.is_empty() {
            "In-game controller layout, deadzones, vibration strength, and aim assist live inside the binary Xbox save container (SettingsProfileSettings~...) and must be adjusted inside the game's Settings menu."
        } else {
            snap.dualsense.in_game_profile_note.as_str()
        };
        widgets::callout_banner(
            ui,
            BadgeTone::Neutral,
            "In-Game Controller Profile (Read-Only Binary Save)",
            note,
            None,
        );

        if dirty_changed {
            self.sync_dirty(state);
        }
    }

    fn effective_env(&self, snap: &ControlsSnapshot, key: &str) -> String {
        if let Some(opt) = self.dualsense_draft.env_overrides.get(key) {
            return opt.clone().unwrap_or_default();
        }
        snap.dualsense
            .env_overrides
            .get(key)
            .cloned()
            .unwrap_or_default()
    }

    fn set_env_draft(&mut self, snap: &ControlsSnapshot, key: &str, val: &str) {
        let orig = snap
            .dualsense
            .env_overrides
            .get(key)
            .map(|s| s.as_str())
            .unwrap_or("");
        if val == orig {
            self.dualsense_draft.env_overrides.remove(key);
        } else if val.is_empty() {
            self.dualsense_draft
                .env_overrides
                .insert(key.to_string(), None);
        } else {
            self.dualsense_draft
                .env_overrides
                .insert(key.to_string(), Some(val.to_string()));
        }
    }

    // ========================================================================
    // TAB 4: MOD HOTKEYS & UNIFIED CONFLICT MATRIX
    // ========================================================================

    fn render_mod_hotkeys_tab(
        &mut self,
        ui: &mut Ui,
        snap: &ControlsSnapshot,
        state: &mut SharedAppState,
    ) {
        let game_running = state.is_game_running();
        let closed_editable = !game_running;
        let nofilter_editable = self.can_edit_nofilter(snap, game_running);
        let mut dirty_changed = false;

        // Section A: Unified Conflict Matrix
        widgets::accent_card(
            ui,
            if snap.conflicts.error_count > 0 {
                theme::accent_crimson()
            } else if snap.conflicts.warning_count > 0 {
                theme::accent_gold()
            } else {
                theme::accent_mint()
            },
            |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    widgets::section_header(
                        ui,
                        "Unified Conflict Matrix",
                        Some("Cross-checks Hustler Engine, TrueKeys, bindings.ini, ViceHook, DrivingOverhaul, Kerosene, NoFilter, and hardcoded mods."),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        widgets::pill_badge(
                            ui,
                            &format!("{} Shadows", snap.conflicts.info_count),
                            BadgeTone::Muted,
                        );
                        widgets::pill_badge(
                            ui,
                            &format!("{} Warnings", snap.conflicts.warning_count),
                            if snap.conflicts.warning_count > 0 {
                                BadgeTone::Gold
                            } else {
                                BadgeTone::Muted
                            },
                        );
                        widgets::pill_badge(
                            ui,
                            &format!("{} Errors", snap.conflicts.error_count),
                            if snap.conflicts.error_count > 0 {
                                BadgeTone::Crimson
                            } else {
                                BadgeTone::Mint
                            },
                        );
                    });
                });

                ui.add_space(8.0);
                widgets::segmented_control(
                    ui,
                    &mut self.conflict_filter,
                    &[
                        (ConflictFilter::All, "All"),
                        (ConflictFilter::Errors, "Errors"),
                        (ConflictFilter::Warnings, "Warnings"),
                        (ConflictFilter::Shadows, "Layer Shadows"),
                    ],
                    true,
                );
                ui.add_space(8.0);

                let items: Vec<&ConflictItemDto> = snap
                    .conflicts
                    .items
                    .iter()
                    .filter(|c| match self.conflict_filter {
                        ConflictFilter::All => true,
                        ConflictFilter::Errors => c.severity == "error",
                        ConflictFilter::Warnings => c.severity == "warning",
                        ConflictFilter::Shadows => c.severity == "info",
                    })
                    .collect();

                if items.is_empty() {
                    ui.label(
                        RichText::new("No conflict items in this severity filter.")
                            .font(theme::font_body(12.0))
                            .color(theme::accent_mint()),
                    );
                } else {
                    for item in items.iter().take(40) {
                        let tone = match item.severity.as_str() {
                            "error" => BadgeTone::Crimson,
                            "warning" => BadgeTone::Gold,
                            _ => BadgeTone::Muted,
                        };
                        Frame::new()
                            .fill(tone.fill())
                            .stroke(Stroke::new(1.0, tone.border()))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    widgets::pill_badge(
                                        ui,
                                        &item.severity.to_ascii_uppercase(),
                                        tone,
                                    );
                                    widgets::pill_badge(ui, &item.key, BadgeTone::Neutral);
                                    if !item.context.is_empty() {
                                        ui.label(
                                            RichText::new(&item.context)
                                                .font(theme::font_mono(11.0))
                                                .color(theme::text_muted()),
                                        );
                                    }
                                    ui.label(
                                        RichText::new(&item.message)
                                            .font(theme::font_body(12.0))
                                            .color(theme::text_primary()),
                                    );
                                });
                                if !item.sources.is_empty() {
                                    ui.horizontal_wrapped(|ui| {
                                        for src in &item.sources {
                                            let s = if src.section.is_empty() {
                                                format!("{} -> {}", src.origin, src.action)
                                            } else {
                                                format!(
                                                    "{} [{}] -> {}",
                                                    src.origin, src.section, src.action
                                                )
                                            };
                                            widgets::pill_badge(ui, &s, BadgeTone::Neutral);
                                        }
                                    });
                                }
                                if let Some(ref sug) = item.suggestion {
                                    ui.label(
                                        RichText::new(format!("Tip: {sug}"))
                                            .font(theme::font_body(11.0))
                                            .color(theme::text_secondary()),
                                    );
                                }
                            });
                        ui.add_space(4.0);
                    }
                }
            },
        );

        ui.add_space(10.0);

        // Search box for mod hotkey panels
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.mod_hotkeys_search)
                    .desired_width(280.0)
                    .hint_text("Filter mod hotkeys (ViceHook, DrivingOverhaul, Kerosene...)"),
            );
            if !self.mod_hotkeys_search.is_empty()
                && widgets::ghost_button(ui, "Clear").clicked()
            {
                self.mod_hotkeys_search.clear();
            }
        });
        ui.add_space(8.0);

        // 1. ViceHook.ini
        widgets::surface_card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let vh = &snap.mod_hotkeys.vicehook;
            ui.horizontal_wrapped(|ui| {
                widgets::section_header(
                    ui,
                    "ViceHook Plugin Loader",
                    Some("Persisted as strict decimal Win32 VK integers (GetPrivateProfileIntW)."),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    widgets::pill_badge(ui, "Game Closed Only", BadgeTone::Gold);
                    widgets::pill_badge(ui, &vh.path, BadgeTone::Neutral);
                });
            });
            ui.add_space(8.0);

            let eff_reload = self
                .mod_hotkeys_draft
                .vicehook_reload
                .unwrap_or(vh.reload_key);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Reload ASI Plugins Key (reload_key)")
                        .font(theme::font_semibold(12.5))
                        .color(theme::text_primary()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let lbl = vk_decimal_label(eff_reload);
                    if ui
                        .add_enabled(
                            closed_editable,
                            egui::Button::new(
                                RichText::new(&lbl)
                                    .font(theme::font_mono(12.0))
                                    .color(theme::accent_teal()),
                            )
                            .fill(theme::with_alpha(theme::accent_teal(), 30))
                            .stroke(Stroke::new(1.0, theme::with_alpha(theme::accent_teal(), 120)))
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        self.open_capture(
                            CaptureTarget::ViceHookReload,
                            CaptureRequest {
                                title: "Bind: ViceHook Reload Key".to_string(),
                                subtitle: format!("{} · [keys] reload_key (decimal VK)", vh.path),
                                mode: CaptureMode::VkOnly,
                                dialect: KeyDialect::VkDecimal,
                                current_value: lbl,
                                allow_unbind: true,
                                allow_auto: false,
                                action_id: None,
                                bindings_slot: None,
                            },
                            state,
                        );
                    }
                });
            });
            ui.add_space(4.0);

            let eff_console = self
                .mod_hotkeys_draft
                .vicehook_console
                .unwrap_or(vh.console_key);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Optional Console Toggle Key (console_key)")
                        .font(theme::font_semibold(12.5))
                        .color(theme::text_primary()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let lbl = eff_console
                        .map(vk_decimal_label)
                        .unwrap_or_else(|| "Unset".to_string());
                    if ui
                        .add_enabled(
                            closed_editable,
                            egui::Button::new(
                                RichText::new(&lbl)
                                    .font(theme::font_mono(12.0))
                                    .color(theme::text_primary()),
                            )
                            .fill(theme::bg_surface_2())
                            .stroke(Stroke::new(1.0, theme::border_strong()))
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        self.open_capture(
                            CaptureTarget::ViceHookConsole,
                            CaptureRequest {
                                title: "Bind: ViceHook Console Key".to_string(),
                                subtitle: format!("{} · [keys] console_key (decimal VK)", vh.path),
                                mode: CaptureMode::VkOnly,
                                dialect: KeyDialect::VkDecimal,
                                current_value: lbl,
                                allow_unbind: true,
                                allow_auto: false,
                                action_id: None,
                                bindings_slot: None,
                            },
                            state,
                        );
                    }
                });
            });
        });

        ui.add_space(8.0);

        // 2. DrivingOverhaul.ini
        widgets::surface_card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let dr = &snap.mod_hotkeys.driving_overhaul;
            ui.horizontal_wrapped(|ui| {
                widgets::section_header(
                    ui,
                    "DrivingOverhaul Controls",
                    Some("4 decimal Win32 VK keys + 5 gamepad button bindings (0 = Off .. 10 = Pad Right)."),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    widgets::pill_badge(ui, "Game Closed Only", BadgeTone::Gold);
                    widgets::pill_badge(ui, &dr.path, BadgeTone::Neutral);
                });
            });
            ui.add_space(8.0);

            for &(key, label, def_vk) in DRIVING_OVERHAUL_VK_KEYS {
                let eff_vk = self
                    .mod_hotkeys_draft
                    .driving_keys
                    .get(key)
                    .copied()
                    .or_else(|| dr.keys.get(key).copied())
                    .unwrap_or(def_vk);
                let lbl = vk_decimal_label(eff_vk);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(label)
                            .font(theme::font_semibold(12.0))
                            .color(theme::text_primary()),
                    );
                    ui.label(
                        RichText::new(key)
                            .font(theme::font_mono(10.5))
                            .color(theme::text_muted()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                closed_editable,
                                egui::Button::new(
                                    RichText::new(&lbl)
                                        .font(theme::font_mono(12.0))
                                        .color(theme::accent_teal()),
                                )
                                .fill(theme::with_alpha(theme::accent_teal(), 30))
                                .stroke(Stroke::new(
                                    1.0,
                                    theme::with_alpha(theme::accent_teal(), 120),
                                ))
                                .corner_radius(CornerRadius::same(6)),
                            )
                            .clicked()
                        {
                            self.open_capture(
                                CaptureTarget::DrivingOverhaulVk(key.to_string()),
                                CaptureRequest {
                                    title: format!("Bind DrivingOverhaul: {label}"),
                                    subtitle: format!("{} · {} (decimal VK)", dr.path, key),
                                    mode: CaptureMode::VkOnly,
                                    dialect: KeyDialect::VkDecimal,
                                    current_value: lbl,
                                    allow_unbind: true,
                                    allow_auto: false,
                                    action_id: None,
                                    bindings_slot: None,
                                },
                                state,
                            );
                        }
                    });
                });
                ui.add_space(3.0);
            }

            ui.separator();

            for &(key, label, def_idx) in DRIVING_OVERHAUL_PAD_KEYS {
                let orig_idx = dr.pad_buttons.get(key).copied().unwrap_or(def_idx);
                let eff_idx = self
                    .mod_hotkeys_draft
                    .driving_pads
                    .get(key)
                    .copied()
                    .unwrap_or(orig_idx);
                let cur_lbl = DRIVING_OVERHAUL_PAD_BUTTONS
                    .iter()
                    .find(|(i, _)| *i == eff_idx)
                    .map(|(_, l)| *l)
                    .unwrap_or("Off");

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(label)
                            .font(theme::font_semibold(12.0))
                            .color(theme::text_primary()),
                    );
                    ui.label(
                        RichText::new(key)
                            .font(theme::font_mono(10.5))
                            .color(theme::text_muted()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                closed_editable,
                                egui::Button::new(
                                    RichText::new("Capture Pad")
                                        .font(theme::font_semibold(11.5))
                                        .color(theme::accent_pink()),
                                )
                                .fill(BadgeTone::Pink.fill())
                                .stroke(Stroke::new(1.0, BadgeTone::Pink.border()))
                                .corner_radius(CornerRadius::same(6)),
                            )
                            .clicked()
                        {
                            self.open_capture(
                                CaptureTarget::DrivingOverhaulPad(key.to_string()),
                                CaptureRequest {
                                    title: format!("Capture Pad Button: {label}"),
                                    subtitle: format!("{} · {}", dr.path, key),
                                    mode: CaptureMode::PadSingle,
                                    dialect: KeyDialect::PadIndex,
                                    current_value: format!("{cur_lbl} ({eff_idx})"),
                                    allow_unbind: true,
                                    allow_auto: false,
                                    action_id: None,
                                    bindings_slot: None,
                                },
                                state,
                            );
                        }

                        let mut sel = eff_idx;
                        ui.add_enabled_ui(closed_editable, |ui| {
                            ComboBox::from_id_salt(("dr_pad", key))
                                .selected_text(format!("{cur_lbl} ({eff_idx})"))
                                .width(126.0)
                                .show_ui(ui, |ui| {
                                    for &(idx, plbl) in DRIVING_OVERHAUL_PAD_BUTTONS {
                                        if ui
                                            .selectable_value(
                                                &mut sel,
                                                idx,
                                                format!("{plbl} ({idx})"),
                                            )
                                            .changed()
                                        {
                                            if idx == orig_idx {
                                                self.mod_hotkeys_draft.driving_pads.remove(key);
                                            } else {
                                                self.mod_hotkeys_draft
                                                    .driving_pads
                                                    .insert(key.to_string(), idx);
                                            }
                                            dirty_changed = true;
                                        }
                                    }
                                });
                        });
                    });
                });
                ui.add_space(3.0);
            }
        });

        ui.add_space(8.0);

        // 3. Kerosene Trainer (`bin\plugins\Kerosene\settings.ini`)
        widgets::surface_card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let ks = &snap.mod_hotkeys.kerosene;
            ui.horizontal_wrapped(|ui| {
                widgets::section_header(
                    ui,
                    "Kerosene Trainer Hotkeys & Macros",
                    Some("14 standalone hotkeys, 15 two-button pad combos, pad_combo_window, and keybind.N chord macros."),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    widgets::pill_badge(
                        ui,
                        "Game Closed Only (Rewritten on Exit)",
                        BadgeTone::Gold,
                    );
                    widgets::pill_badge(ui, &ks.path, BadgeTone::Neutral);
                });
            });
            ui.add_space(8.0);

            // pad_combo_window slider
            let orig_win = ks.pad_combo_window.clamp(30, 1500);
            let mut cur_win = self.mod_hotkeys_draft.kerosene_window.unwrap_or(orig_win);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Pad Combo Hold Window (pad_combo_window)")
                        .font(theme::font_semibold(12.0))
                        .color(theme::text_primary()),
                );
                ui.add_enabled_ui(closed_editable, |ui| {
                    if ui
                        .add(egui::Slider::new(&mut cur_win, 30..=1500).suffix(" ms"))
                        .changed()
                    {
                        if cur_win == orig_win {
                            self.mod_hotkeys_draft.kerosene_window = None;
                        } else {
                            self.mod_hotkeys_draft.kerosene_window = Some(cur_win);
                        }
                        dirty_changed = true;
                    }
                });
            });

            ui.add_space(6.0);

            // Section toggles inside Kerosene card (keep layout tidy & snappy)
            ui.horizontal_wrapped(|ui| {
                let hk_lbl = if self.kerosene_show_hotkeys {
                    "Hide 14 Keyboard Hotkeys"
                } else {
                    "Show 14 Keyboard Hotkeys"
                };
                if widgets::accent_button(ui, hk_lbl, BadgeTone::Teal).clicked() {
                    self.kerosene_show_hotkeys = !self.kerosene_show_hotkeys;
                }
                let pad_lbl = if self.kerosene_show_pads {
                    "Hide 15 Pad Combos"
                } else {
                    "Show 15 Pad Combos"
                };
                if widgets::accent_button(ui, pad_lbl, BadgeTone::Violet).clicked() {
                    self.kerosene_show_pads = !self.kerosene_show_pads;
                }
                let mac_count = self
                    .mod_hotkeys_draft
                    .kerosene_keybinds
                    .as_ref()
                    .map(|v| v.len())
                    .unwrap_or(ks.keybinds.len());
                let mac_lbl = if self.kerosene_show_macros {
                    format!("Hide keybind.N Macros ({mac_count})")
                } else {
                    format!("Edit keybind.N Macros ({mac_count})")
                };
                if widgets::accent_button(ui, &mac_lbl, BadgeTone::Pink).clicked() {
                    self.kerosene_show_macros = !self.kerosene_show_macros;
                }
            });

            let mq = self.mod_hotkeys_search.trim().to_ascii_lowercase();
            let auto_expand_hk = !mq.is_empty()
                && KEROSENE_HOTKEY_KEYS
                    .iter()
                    .any(|k| k.to_ascii_lowercase().contains(&mq));
            let auto_expand_pads = !mq.is_empty()
                && KEROSENE_PAD_KEYS
                    .iter()
                    .any(|k| k.to_ascii_lowercase().contains(&mq));

            if self.kerosene_show_hotkeys || auto_expand_hk {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                for &k in KEROSENE_HOTKEY_KEYS {
                    if !mq.is_empty() && !k.to_ascii_lowercase().contains(&mq) {
                        continue;
                    }
                    let cur = self
                        .mod_hotkeys_draft
                        .kerosene_hotkeys
                        .get(k)
                        .or_else(|| ks.hotkeys.get(k))
                        .cloned()
                        .unwrap_or_else(|| "none".to_string());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(k)
                                .font(theme::font_mono(12.0))
                                .color(theme::text_primary()),
                        );
                        if k == "menu_key" {
                            widgets::pill_badge(ui, "Cannot be none", BadgeTone::Gold);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add_enabled(
                                    closed_editable,
                                    egui::Button::new(
                                        RichText::new(&cur)
                                            .font(theme::font_mono(11.5))
                                            .color(theme::accent_teal()),
                                    )
                                    .fill(theme::with_alpha(theme::accent_teal(), 26))
                                    .stroke(Stroke::new(
                                        1.0,
                                        theme::with_alpha(theme::accent_teal(), 110),
                                    ))
                                    .corner_radius(CornerRadius::same(6))
                                    .min_size(Vec2::new(88.0, 24.0)),
                                )
                                .clicked()
                            {
                                self.open_capture(
                                    CaptureTarget::KeroseneHotkey(k.to_string()),
                                    CaptureRequest {
                                        title: format!("Bind Kerosene: {k}"),
                                        subtitle: format!("{} · Standalone hotkey", ks.path),
                                        mode: CaptureMode::SingleKey,
                                        dialect: KeyDialect::Kerosene,
                                        current_value: cur.clone(),
                                        allow_unbind: k != "menu_key",
                                        allow_auto: true,
                                        action_id: None,
                                        bindings_slot: None,
                                    },
                                    state,
                                );
                            }
                        });
                    });
                    ui.add_space(2.0);
                }
            }

            if self.kerosene_show_pads || auto_expand_pads {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                for &k in KEROSENE_PAD_KEYS {
                    if !mq.is_empty() && !k.to_ascii_lowercase().contains(&mq) {
                        continue;
                    }
                    let cur = self
                        .mod_hotkeys_draft
                        .kerosene_pads
                        .get(k)
                        .or_else(|| ks.pad_combos.get(k))
                        .cloned()
                        .unwrap_or_else(|| "none".to_string());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(k)
                                .font(theme::font_mono(12.0))
                                .color(theme::text_primary()),
                        );
                        if cur.eq_ignore_ascii_case("RB+Right") && k != "menu_pad" {
                            widgets::pill_badge(ui, "Menu Combo Clash", BadgeTone::Gold);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add_enabled(
                                    closed_editable,
                                    egui::Button::new(
                                        RichText::new(&cur)
                                            .font(theme::font_mono(11.5))
                                            .color(theme::accent_violet()),
                                    )
                                    .fill(theme::with_alpha(theme::accent_violet(), 30))
                                    .stroke(Stroke::new(
                                        1.0,
                                        theme::with_alpha(theme::accent_violet(), 120),
                                    ))
                                    .corner_radius(CornerRadius::same(6))
                                    .min_size(Vec2::new(98.0, 24.0)),
                                )
                                .clicked()
                            {
                                self.open_capture(
                                    CaptureTarget::KerosenePad(k.to_string()),
                                    CaptureRequest {
                                        title: format!("Bind Kerosene Pad: {k}"),
                                        subtitle: format!(
                                            "{} · 2-button hold combo",
                                            ks.path
                                        ),
                                        mode: CaptureMode::PadCombo,
                                        dialect: KeyDialect::PadCombo,
                                        current_value: cur.clone(),
                                        allow_unbind: true,
                                        allow_auto: k == "menu_pad",
                                        action_id: None,
                                        bindings_slot: None,
                                    },
                                    state,
                                );
                            }
                        });
                    });
                    ui.add_space(2.0);
                }
            }

            if self.kerosene_show_macros {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                let mut macros = self
                    .mod_hotkeys_draft
                    .kerosene_keybinds
                    .clone()
                    .unwrap_or_else(|| ks.keybinds.clone());
                let mut macros_modified = false;
                let mut remove_idx: Option<usize> = None;

                for (idx, m) in macros.iter_mut().enumerate() {
                    Frame::new()
                        .fill(theme::bg_surface_2())
                        .stroke(Stroke::new(1.0, theme::border_subtle()))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(format!("keybind.{}", m.index))
                                        .font(theme::font_mono(11.0))
                                        .color(theme::text_muted()),
                                );
                                if ui
                                    .add_enabled(
                                        closed_editable,
                                        egui::Button::new(
                                            RichText::new(&m.key_chord)
                                                .font(theme::font_mono(11.5))
                                                .color(theme::accent_pink()),
                                        )
                                        .fill(BadgeTone::Pink.fill())
                                        .stroke(Stroke::new(1.0, BadgeTone::Pink.border()))
                                        .corner_radius(CornerRadius::same(5)),
                                    )
                                    .on_hover_text("Click to capture chord (e.g. Ctrl+Shift+Page Up)")
                                    .clicked()
                                {
                                    self.open_capture(
                                        CaptureTarget::KeroseneMacroChord(idx),
                                        CaptureRequest {
                                            title: format!("Bind keybind.{} Chord", m.index),
                                            subtitle: "Kerosene macro chord ([Ctrl+][Alt+][Shift+]<key>)"
                                                .to_string(),
                                            mode: CaptureMode::Chord,
                                            dialect: KeyDialect::KeroseneChord,
                                            current_value: m.key_chord.clone(),
                                            allow_unbind: true,
                                            allow_auto: false,
                                            action_id: None,
                                            bindings_slot: None,
                                        },
                                        state,
                                    );
                                }
                                if ui
                                    .add_enabled(
                                        closed_editable,
                                        egui::Button::new(
                                            RichText::new(&m.pad_combo)
                                                .font(theme::font_mono(11.5))
                                                .color(theme::accent_violet()),
                                        )
                                        .fill(BadgeTone::Violet.fill())
                                        .stroke(Stroke::new(1.0, BadgeTone::Violet.border()))
                                        .corner_radius(CornerRadius::same(5)),
                                    )
                                    .clicked()
                                {
                                    self.open_capture(
                                        CaptureTarget::KeroseneMacroPad(idx),
                                        CaptureRequest {
                                            title: format!("Bind keybind.{} Pad Combo", m.index),
                                            subtitle: "Kerosene 2-button pad combo".to_string(),
                                            mode: CaptureMode::PadCombo,
                                            dialect: KeyDialect::PadCombo,
                                            current_value: m.pad_combo.clone(),
                                            allow_unbind: true,
                                            allow_auto: false,
                                            action_id: None,
                                            bindings_slot: None,
                                        },
                                        state,
                                    );
                                }

                                let when_lbl = match m.when {
                                    1 => "On Foot",
                                    2 => "In Vehicle",
                                    _ => "Always",
                                };
                                ui.add_enabled_ui(closed_editable, |ui| {
                                    ComboBox::from_id_salt(("ks_when", idx))
                                        .selected_text(when_lbl)
                                        .width(86.0)
                                        .show_ui(ui, |ui| {
                                            if ui.selectable_value(&mut m.when, 0, "Always").changed()
                                                || ui
                                                    .selectable_value(&mut m.when, 1, "On Foot")
                                                    .changed()
                                                || ui
                                                    .selectable_value(&mut m.when, 2, "In Vehicle")
                                                    .changed()
                                            {
                                                macros_modified = true;
                                            }
                                        });
                                });

                                let mut keep = m.keep_from_game != 0;
                                if ui
                                    .add_enabled(
                                        closed_editable,
                                        egui::Checkbox::new(&mut keep, "Keep"),
                                    )
                                    .changed()
                                {
                                    m.keep_from_game = u8::from(keep);
                                    macros_modified = true;
                                }

                                if ui
                                    .add_enabled(
                                        closed_editable,
                                        TextEdit::singleline(&mut m.page)
                                            .desired_width(96.0)
                                            .hint_text("Page"),
                                    )
                                    .changed()
                                {
                                    macros_modified = true;
                                }
                                if ui
                                    .add_enabled(
                                        closed_editable,
                                        TextEdit::singleline(&mut m.row)
                                            .desired_width(116.0)
                                            .hint_text("Row"),
                                    )
                                    .changed()
                                {
                                    macros_modified = true;
                                }
                                if closed_editable && widgets::ghost_button(ui, "Del").clicked() {
                                    remove_idx = Some(idx);
                                }
                            });
                        });
                    ui.add_space(3.0);
                }

                if let Some(ri) = remove_idx {
                    macros.remove(ri);
                    for (i, m) in macros.iter_mut().enumerate() {
                        m.index = i as u32;
                    }
                    macros_modified = true;
                }
                if closed_editable && widgets::secondary_button(ui, "+ Add Macro").clicked() {
                    let next_idx = macros.len() as u32;
                    macros.push(KeroseneKeybindMacro {
                        index: next_idx,
                        key_chord: "none".to_string(),
                        pad_combo: "none".to_string(),
                        when: 0,
                        keep_from_game: 0,
                        page: String::new(),
                        row: String::new(),
                    });
                    macros_modified = true;
                }
                if macros_modified {
                    self.mod_hotkeys_draft.kerosene_keybinds = Some(macros);
                    dirty_changed = true;
                }
            }
        });

        ui.add_space(8.0);

        // 4. WardrobeStudio.ini + 5. nofilter.luau + 6. vise.ini
        widgets::surface_card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            widgets::section_header(
                ui,
                "WardrobeStudio, NoFilter & VISE Input Options",
                Some("Shop input guards, hot-reloadable NoFilter compare_key, and VISE cursor control."),
            );
            ui.add_space(8.0);

            // WardrobeStudio.ini `[Shop]`
            let ws = &snap.mod_hotkeys.wardrobe_studio;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("WardrobeStudio [Shop]")
                        .font(theme::font_semibold(12.5))
                        .color(theme::accent_pink()),
                );
                widgets::pill_badge(ui, &ws.path, BadgeTone::Neutral);
                widgets::pill_badge(ui, "Game Closed Only", BadgeTone::Gold);
            });
            ui.add_space(4.0);

            for (key, label, orig) in [
                ("mouse_zoom", "Mouse Wheel Zoom in Wardrobe", ws.mouse_zoom),
                (
                    "turn_keys_block",
                    "Block Turn Keys While Typing",
                    ws.turn_keys_block,
                ),
                (
                    "turn_keys_guard",
                    "Guard Character Turn Keys",
                    ws.turn_keys_guard,
                ),
            ] {
                let cur = self
                    .mod_hotkeys_draft
                    .wardrobe
                    .get(key)
                    .copied()
                    .unwrap_or(orig);
                let mut on = cur != 0;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(label)
                            .font(theme::font_body(12.0))
                            .color(theme::text_primary()),
                    );
                    ui.label(
                        RichText::new(key)
                            .font(theme::font_mono(10.5))
                            .color(theme::text_muted()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::toggle_switch(ui, &mut on, closed_editable).changed() {
                            let v = u8::from(on);
                            if v == orig {
                                self.mod_hotkeys_draft.wardrobe.remove(key);
                            } else {
                                self.mod_hotkeys_draft.wardrobe.insert(key.to_string(), v);
                            }
                            dirty_changed = true;
                        }
                    });
                });
            }

            let cur_arrows = self
                .mod_hotkeys_draft
                .wardrobe
                .get("truekeys_arrows")
                .copied()
                .unwrap_or(ws.truekeys_arrows);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("TrueKeys Arrow Navigation (truekeys_arrows)")
                        .font(theme::font_body(12.0))
                        .color(theme::text_primary()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut sel = cur_arrows;
                    let txt = match sel {
                        0 => "0 - Off",
                        1 => "1 - Auto",
                        _ => "2 - Always",
                    };
                    ui.add_enabled_ui(closed_editable, |ui| {
                        ComboBox::from_id_salt("ws_tk_arrows")
                            .selected_text(txt)
                            .width(120.0)
                            .show_ui(ui, |ui| {
                                for (v, l) in [(0u8, "0 - Off"), (1, "1 - Auto"), (2, "2 - Always")]
                                {
                                    if ui.selectable_value(&mut sel, v, l).changed() {
                                        if v == ws.truekeys_arrows {
                                            self.mod_hotkeys_draft
                                                .wardrobe
                                                .remove("truekeys_arrows");
                                        } else {
                                            self.mod_hotkeys_draft
                                                .wardrobe
                                                .insert("truekeys_arrows".to_string(), v);
                                        }
                                        dirty_changed = true;
                                    }
                                }
                            });
                    });
                });
            });

            ui.separator();

            // nofilter.luau `compare_key` (hot-reloadable when enable_luau_watch = true!)
            let nf = &snap.mod_hotkeys.nofilter;
            let eff_nf = self
                .mod_hotkeys_draft
                .nofilter_compare
                .as_deref()
                .unwrap_or(&nf.compare_key)
                .to_string();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("NoFilter Compare Toggle (compare_key)")
                        .font(theme::font_semibold(12.5))
                        .color(theme::text_primary()),
                );
                widgets::pill_badge(ui, &nf.path, BadgeTone::Neutral);
                if nf.hot_reload_enabled {
                    widgets::pill_badge(ui, "Hot Reload (Luau Watch)", BadgeTone::Teal);
                } else {
                    widgets::pill_badge(ui, "Restart Required", BadgeTone::Gold);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let disp = if eff_nf.trim().is_empty() {
                        "Unbound".to_string()
                    } else {
                        eff_nf.to_string()
                    };
                    if ui
                        .add_enabled(
                            nofilter_editable && nf.exists,
                            egui::Button::new(
                                RichText::new(&disp)
                                    .font(theme::font_mono(12.0))
                                    .color(theme::accent_teal()),
                            )
                            .fill(theme::with_alpha(theme::accent_teal(), 30))
                            .stroke(Stroke::new(1.0, theme::with_alpha(theme::accent_teal(), 120)))
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        self.open_capture(
                            CaptureTarget::NoFilterCompare,
                            CaptureRequest {
                                title: "Bind: NoFilter Compare Key".to_string(),
                                subtitle: format!("{} · compare_key", nf.path),
                                mode: CaptureMode::VkOnly,
                                dialect: KeyDialect::TrueKeys,
                                current_value: eff_nf.to_string(),
                                allow_unbind: true,
                                allow_auto: false,
                                action_id: None,
                                bindings_slot: None,
                            },
                            state,
                        );
                    }
                });
            });

            ui.separator();

            // vise.ini `hide_cursor`
            let vs = &snap.mod_hotkeys.vise;
            let mut hide_cur = self
                .mod_hotkeys_draft
                .vise_hide_cursor
                .unwrap_or(vs.hide_cursor);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("VISE Hide Windows Cursor (hide_cursor)")
                        .font(theme::font_semibold(12.5))
                        .color(theme::text_primary()),
                );
                widgets::pill_badge(ui, &vs.path, BadgeTone::Neutral);
                widgets::pill_badge(ui, "Restart Required", BadgeTone::Gold);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::toggle_switch(ui, &mut hide_cur, closed_editable).changed() {
                        if hide_cur == vs.hide_cursor {
                            self.mod_hotkeys_draft.vise_hide_cursor = None;
                        } else {
                            self.mod_hotkeys_draft.vise_hide_cursor = Some(hide_cur);
                        }
                        dirty_changed = true;
                    }
                });
            });
        });

        ui.add_space(8.0);

        // Section C: Read-Only Reserved Engine & Hardcoded Mod Keys Table
        widgets::surface_card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            widgets::section_header(
                ui,
                "Reserved Engine & Hardcoded Mod Keys (Read-Only Reference)",
                Some("Built-in Hustler, TrueKeys diagnostic, and non-configurable mod hotkeys monitored by the Conflict Matrix."),
            );
            ui.add_space(8.0);

            for ro in &snap.mod_hotkeys.read_only_hotkeys {
                ui.horizontal_wrapped(|ui| {
                    widgets::pill_badge(
                        ui,
                        &ro.key,
                        if ro.category == "engine" {
                            BadgeTone::Crimson
                        } else if ro.active {
                            BadgeTone::Teal
                        } else {
                            BadgeTone::Muted
                        },
                    );
                    ui.label(
                        RichText::new(&ro.source)
                            .font(theme::font_semibold(12.0))
                            .color(theme::text_primary()),
                    );
                    ui.label(
                        RichText::new(&ro.description)
                            .font(theme::font_body(12.0))
                            .color(theme::text_secondary()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        widgets::pill_badge(
                            ui,
                            if ro.active { "Active" } else { "Inactive" },
                            if ro.active {
                                BadgeTone::Mint
                            } else {
                                BadgeTone::Muted
                            },
                        );
                        ui.label(
                            RichText::new(&ro.file)
                                .font(theme::font_mono(10.5))
                                .color(theme::text_muted()),
                        );
                    });
                });
                ui.separator();
            }
        });

        if dirty_changed {
            self.sync_dirty(state);
        }
    }

    fn render_switch_engine_modal(&mut self, ctx: &egui::Context, state: &SharedAppState) {
        let Some(target) = self.confirm_switch_engine.clone() else {
            return;
        };
        let screen = ctx.content_rect();
        let (title, desc) = if target == "truekeys" {
            (
                "Switch Active KBM Engine to TrueKeys?",
                "Atomically enables bin\\mods\\truekeys.dll and sets Enabled = 0 in bindings.ini to prevent dual keyboard/mouse hook collisions.",
            )
        } else {
            (
                "Switch Active KBM Engine to Hustler Built-In?",
                "Atomically renames bin\\mods\\truekeys.dll to .disabled and sets Enabled = 1 in bindings.ini (seeding DEFAULT_BINDINGS_INI if needed).",
            )
        };

        Area::new(Id::unique("ctrl_switch_engine_backdrop"))
            .fixed_pos(screen.min)
            .order(Order::Middle)
            .fade_in(false)
            .interactable(true)
            .show(ctx, |ui| {
                let (r, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    r,
                    CornerRadius::ZERO,
                    Color32::from_black_alpha(crate::native_ui::accessibility::modal_scrim_alpha()),
                );
            });

        Area::new(Id::unique("ctrl_switch_engine_dialog"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(Order::Foreground)
            .fade_in(false)
            .interactable(true)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(theme::bg_surface_1())
                    .stroke(Stroke::new(1.2, theme::border_pink_glow()))
                    .corner_radius(CornerRadius::same(theme::RADIUS_LG))
                    .inner_margin(Margin::same(20))
                    .show(ui, |ui| {
                        ui.set_width(440.0);
                        ui.label(
                            RichText::new(title)
                                .font(theme::font_display(16.0))
                                .color(theme::text_primary()),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(desc)
                                .font(theme::font_body(12.5))
                                .color(theme::text_secondary()),
                        );
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if widgets::gradient_cta_button(
                                    ui,
                                    "Confirm Switch",
                                    None,
                                    Vec2::new(136.0, 32.0),
                                    true,
                                )
                                .clicked()
                                {
                                    state.rpc.call(
                                        "ctrl:switch_engine",
                                        "controls:switch_kbm_engine",
                                        json!({ "target": target }),
                                    );
                                    self.confirm_switch_engine = None;
                                }
                                if widgets::secondary_button(ui, "Cancel").clicked() {
                                    self.confirm_switch_engine = None;
                                }
                            });
                        });
                    });
            });
    }
}

impl LauncherView for ControlsView {
    fn on_enter(&mut self, state: &mut SharedAppState) {
        self.apply_requested_subtab(state);
        self.load_state(state);
    }

    fn on_leave(&mut self, _state: &mut SharedAppState) {
        self.expert_show_action_picker = false;
        self.release_action_names();
        self.expert_action_query.clear();
        self.expert_action_query.shrink_to_fit();
        // Release the full parsed TrueKeys/Bindings/Hotkeys snapshot when idle & clean
        // (drafts and open capture sessions stay untouched).
        if !self.has_any_draft() && !self.capture_modal.is_open() && !self.saving {
            self.snapshot = None;
        }
    }

    fn on_rpc_response(&mut self, msg: &RpcResponseMsg, state: &mut SharedAppState) -> bool {
        match msg.tag.as_str() {
            "ctrl:get_action_names" => {
                self.action_names_loading = false;
                if let Ok(val) = &msg.result {
                    if let Some(arr) = val.get("action_names") {
                        if let Ok(list) =
                            serde_json::from_value::<Vec<TrueKeysActionNameDto>>(arr.clone())
                        {
                            self.lazy_action_names = list;
                        }
                    }
                }
                true
            }
            "ctrl:get_state" => {
                self.loading = false;
                match &msg.result {
                    Ok(val) => match serde_json::from_value::<ControlsSnapshot>(val.clone()) {
                        Ok(snap) => {
                            state.nav_badges.controls_conflicts =
                                snap.conflicts.error_count + snap.conflicts.warning_count;
                            self.lightbar_hex_input = snap
                                .dualsense
                                .env_overrides
                                .get("LARP_DS_LIGHTBAR")
                                .cloned()
                                .unwrap_or_default();
                            self.snapshot = Some(snap);
                            self.load_error = None;
                            if state.active_route == Route::Controls {
                                state.view_ready_for_screenshot = true;
                            }

                            if state.screenshot_state.as_deref() == Some("key_capture")
                                && !self.screenshot_modal_opened
                            {
                                self.screenshot_modal_opened = true;
                                self.capture_modal.open_screenshot_demo();
                            }
                        }
                        Err(e) => {
                            self.load_error = Some(format!("Failed to parse controls state: {e}"));
                            if state.active_route == Route::Controls {
                                state.view_ready_for_screenshot = true;
                            }
                        }
                    },
                    Err(err) => {
                        self.load_error = Some(err.message.clone());
                        if state.active_route == Route::Controls {
                            state.view_ready_for_screenshot = true;
                        }
                    }
                }
                true
            }
            "ctrl:switch_engine" => {
                match &msg.result {
                    Ok(_) => {
                        state.push_toast(
                            BadgeTone::Mint,
                            "KBM Engine Switched",
                            "Updated active keyboard & mouse engine safely.",
                        );
                        self.load_state(state);
                        state.refresh_global_state();
                    }
                    Err(err) => {
                        state.push_toast(BadgeTone::Crimson, "Engine Switch Failed", &err.message);
                    }
                }
                true
            }
            "ctrl:save_truekeys" => {
                self.saving = false;
                match &msg.result {
                    Ok(val) => {
                        self.tk_draft.clear();
                        self.expert_editing_line = None;
                        self.sync_dirty(state);

                        let problems = val
                            .pointer("/truekeys_status/problems")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        let problem_lines: Vec<String> = val
                            .pointer("/truekeys_status/problem_lines")
                            .and_then(|v| v.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let backup_id = val
                            .pointer("/outcome/backup_id")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());

                        if problems > 0 {
                            self.post_save_rollback = Some(PostSaveRollback {
                                backup_id,
                                problems,
                                problem_lines,
                            });
                            state.push_toast(
                                BadgeTone::Crimson,
                                "TrueKeys Health Warning",
                                format!(
                                    "truekeys-status.txt reported {problems} problem(s) — use 1-Click Rollback in Controls Lab."
                                ),
                            );
                        } else {
                            self.post_save_rollback = None;
                            let msg_txt = if state.is_game_running() && self.live_reload_unlocked {
                                "Saved bin\\truekeys.ini and verified 0 live-reload problems."
                            } else {
                                "Saved bin\\truekeys.ini with automatic atomic backup."
                            };
                            state.push_toast(BadgeTone::Mint, "TrueKeys Saved", msg_txt);
                        }
                        self.load_state(state);
                    }
                    Err(err) => {
                        state.push_toast(BadgeTone::Crimson, "Save TrueKeys Failed", &err.message);
                    }
                }
                true
            }
            "ctrl:save_bindings" => {
                self.saving = false;
                match &msg.result {
                    Ok(_) => {
                        self.bindings_draft.clear();
                        self.sync_dirty(state);
                        state.push_toast(
                            BadgeTone::Mint,
                            "Hustler Bindings Saved",
                            "Updated bindings.ini safely.",
                        );
                        self.load_state(state);
                    }
                    Err(err) => {
                        state.push_toast(BadgeTone::Crimson, "Save Bindings Failed", &err.message);
                    }
                }
                true
            }
            "ctrl:save_dualsense" => {
                self.saving = false;
                match &msg.result {
                    Ok(_) => {
                        self.dualsense_draft.clear();
                        self.sync_dirty(state);
                        state.push_toast(
                            BadgeTone::Mint,
                            "DualSense & Env Saved",
                            "Updated settings.ini and direct-launch LARP_* overrides.",
                        );
                        self.load_state(state);
                        state.refresh_global_state();
                    }
                    Err(err) => {
                        state.push_toast(BadgeTone::Crimson, "Save DualSense Failed", &err.message);
                    }
                }
                true
            }
            "ctrl:save_mod_hotkeys" => {
                self.saving = false;
                match &msg.result {
                    Ok(_) => {
                        self.mod_hotkeys_draft.clear();
                        self.sync_dirty(state);
                        state.push_toast(
                            BadgeTone::Mint,
                            "Mod Hotkeys Saved",
                            "Updated mod hotkey configs with atomic backup.",
                        );
                        self.load_state(state);
                    }
                    Err(err) => {
                        state.push_toast(
                            BadgeTone::Crimson,
                            "Save Mod Hotkeys Failed",
                            &err.message,
                        );
                    }
                }
                true
            }
            "ctrl:check_conflicts" => {
                if let Ok(ref val) = msg.result {
                    self.capture_modal.on_conflict_preview(val);
                }
                true
            }
            "ctrl:reset" => {
                match &msg.result {
                    Ok(_) => {
                        self.clear_all_drafts(state);
                        self.post_save_rollback = None;
                        state.push_toast(
                            BadgeTone::Mint,
                            "Controls Restored",
                            "Restored configuration cleanly.",
                        );
                        self.load_state(state);
                    }
                    Err(err) => {
                        state.push_toast(BadgeTone::Crimson, "Restore Failed", &err.message);
                    }
                }
                true
            }
            "ctrl:rollback" => {
                match &msg.result {
                    Ok(_) => {
                        self.post_save_rollback = None;
                        state.push_toast(
                            BadgeTone::Mint,
                            "Rollback Restored",
                            "Restored previous bin\\truekeys.ini snapshot from Backup Vault.",
                        );
                        self.load_state(state);
                    }
                    Err(err) => {
                        state.push_toast(BadgeTone::Crimson, "Rollback Failed", &err.message);
                    }
                }
                true
            }
            "ctrl:start_capture" | "ctrl:stop_capture" => true,
            _ => false,
        }
    }

    fn on_event(&mut self, event: &str, payload: &Value, state: &mut SharedAppState) {
        match event {
            "key_captured" => {
                self.capture_modal.on_hw_key_event(payload, state);
            }
            "game_state_changed" => {
                if !state.is_game_running() {
                    self.live_reload_unlocked = false;
                }
                if state.active_route == Route::Controls && !self.loading {
                    self.load_state(state);
                }
            }
            _ => {}
        }
    }

    fn save_draft(&mut self, state: &mut SharedAppState) {
        if self.has_any_draft() {
            self.commit_all_drafts(state);
        }
    }

    fn discard_draft(&mut self, state: &mut SharedAppState) {
        self.clear_all_drafts(state);
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        self.apply_requested_subtab(state);

        if self.loaded_console != Some(state.console_tier) && !self.loading {
            self.load_state(state);
        }

        if let Some(ref err) = self.load_error.clone() {
            if widgets::callout_banner(
                ui,
                BadgeTone::Crimson,
                "Failed to Load Controls State",
                err,
                Some("Retry"),
            ) {
                self.load_state(state);
            }
            return;
        }

        let Some(snap) = self.snapshot.clone() else {
            widgets::loading_spinner_row(ui, "Inspecting TrueKeys, bindings.ini, DualSense & mod hotkeys...");
            return;
        };

        self.render_header(ui, &snap, state);
        ui.add_space(10.0);

        self.render_arbitration_banner(ui, &snap, state);
        ui.add_space(8.0);

        self.render_live_reload_bar(ui, &snap, state);
        self.render_post_save_rollback_banner(ui, state);

        // 4 Workspace Sub-Tabs
        let conflict_cnt = snap.conflicts.error_count + snap.conflicts.warning_count;
        let mod_tab_lbl = if conflict_cnt > 0 {
            format!("Mod Hotkeys & Conflicts ({conflict_cnt})")
        } else {
            "Mod Hotkeys & Conflicts".to_string()
        };
        widgets::segmented_control(
            ui,
            &mut self.active_tab,
            &[
                (ControlsTab::TrueKeys, "TrueKeys"),
                (ControlsTab::Bindings, "Hustler Built-In"),
                (ControlsTab::DualSense, "Controller & DualSense"),
                (ControlsTab::ModHotkeys, &mod_tab_lbl),
            ],
            true,
        );
        ui.add_space(10.0);

        // Main scrollable workspace body
        ScrollArea::vertical()
            .id_salt("controls_main_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| match self.active_tab {
                ControlsTab::TrueKeys => self.render_truekeys_tab(ui, &snap, state),
                ControlsTab::Bindings => self.render_bindings_tab(ui, &snap, state),
                ControlsTab::DualSense => self.render_dualsense_tab(ui, &snap, state),
                ControlsTab::ModHotkeys => self.render_mod_hotkeys_tab(ui, &snap, state),
            });

        // Modals (rendered in Foreground above main workspace)
        let ctx = ui.ctx().clone();
        self.render_switch_engine_modal(&ctx, state);

        if let Some(outcome) = self.capture_modal.show(&ctx, state) {
            if let Some(target) = self.active_capture_target.take() {
                self.apply_capture_outcome(target, outcome, state);
            }
        }
    }
}

fn split_hustler_keys(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none"))
        .map(|s| s.to_string())
        .collect()
}

fn parse_lightbar_color(val: &str) -> Option<Color32> {
    let t = val.trim();
    match t.to_ascii_lowercase().as_str() {
        "blue" => Some(Color32::from_rgb(0x25, 0x63, 0xEB)),
        "red" => Some(Color32::from_rgb(0xEF, 0x44, 0x44)),
        "amber" | "orange" => Some(Color32::from_rgb(0xF5, 0x9E, 0x0B)),
        "magenta" | "pink" => Some(theme::accent_pink()),
        "white" => Some(Color32::from_rgb(0xF4, 0xF4, 0xFA)),
        _ => {
            let hex = t.strip_prefix('#').unwrap_or(t);
            if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some(Color32::from_rgb(r, g, b))
            } else {
                None
            }
        }
    }
}
