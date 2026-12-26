use crate::core::downloader::{DownloadKind, DownloadProgressEvent, ReleaseAsset, SystemNetProfile};
use crate::core::paths::ConsoleTier;
use crate::native_ui::bridge::RpcResponseMsg;
use crate::native_ui::state::{LaunchMode, Route, SharedAppState};
use crate::native_ui::theme;
use crate::native_ui::views::LauncherView;
use crate::native_ui::widgets::{self, BadgeTone};
use crate::services::runners::discovery::{
    RunnerCapabilities, RunnerRecord, RunnerStatus, SuggestedCustomRunner,
};
use crate::services::runners::download::{RunnerCatalogEntry, RunnerReleaseLookupResult};
use crate::services::runners::{DataDirMode, EnvPolicy, ResolvedRunnerSpec, RunnerKind, RunnerSource};
use egui::{
    Align, Align2, Area, Color32, ComboBox, CornerRadius, Frame, Id, Layout, Margin, Order, Pos2,
    Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, Vec2, Window,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunnerFilter {
    All,
    Builtin,
    Discovered,
    Custom,
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditorMode {
    Add,
    Duplicate,
    EditCustom,
    Override,
}

#[derive(Debug, Clone)]
struct RunnerEditorState {
    mode: EditorMode,
    target_id: Option<String>,
    target_is_builtin: bool,
    name: String,
    kind: RunnerKind,
    root_dir: String,
    exe_path: String,
    working_dir: String,
    args_text: String,
    env_text: String,
    data_dir_mode: DataDirMode,
    tags_text: String,
    notes: String,
    set_active: bool,
    saving: bool,
    error: Option<String>,
}

impl RunnerEditorState {
    fn new_add() -> Self {
        Self {
            mode: EditorMode::Add,
            target_id: None,
            target_is_builtin: false,
            name: String::new(),
            kind: RunnerKind::CustomExe,
            root_dir: String::new(),
            exe_path: String::new(),
            working_dir: String::new(),
            args_text: "-skipToIIS".to_string(),
            env_text: String::new(),
            data_dir_mode: DataDirMode::RunnerLocal,
            tags_text: String::new(),
            notes: String::new(),
            set_active: false,
            saving: false,
            error: None,
        }
    }

    fn from_record(mode: EditorMode, r: &RunnerRecord) -> Self {
        let name = if mode == EditorMode::Duplicate {
            format!("{} (Copy)", r.name)
        } else {
            r.name.clone()
        };
        Self {
            mode,
            target_id: if matches!(mode, EditorMode::EditCustom | EditorMode::Override) {
                Some(r.id.clone())
            } else {
                None
            },
            target_is_builtin: r.is_builtin,
            name,
            kind: r.kind,
            root_dir: r.root_dir.clone(),
            exe_path: r.exe_path.clone(),
            working_dir: r.working_dir.clone(),
            args_text: r.args.join("\n"),
            env_text: serialize_env_map(&r.env_overrides),
            data_dir_mode: r.data_dir_mode,
            tags_text: r.tags.join(", "),
            notes: r.notes.clone().unwrap_or_default(),
            set_active: false,
            saving: false,
            error: None,
        }
    }

    fn is_override_only(&self) -> bool {
        self.mode == EditorMode::Override
    }

    fn is_add_like(&self) -> bool {
        matches!(self.mode, EditorMode::Add | EditorMode::Duplicate)
    }

    fn apply_suggested(&mut self, s: SuggestedCustomRunner) {
        self.name = s.name;
        self.kind = s.kind;
        self.root_dir = s.root_dir;
        self.exe_path = s.exe_path;
        self.working_dir = s.working_dir;
        self.args_text = s.args.join("\n");
        self.data_dir_mode = s.data_dir_mode;
        self.tags_text = s.tags.join(", ");
        self.notes = s.notes.unwrap_or_default();
        self.error = None;
    }

    fn apply_arg_template(&mut self, kind: RunnerKind) {
        self.args_text = match kind {
            RunnerKind::Vodka | RunnerKind::LarpDirect => {
                "run\n{game_exe}\n--execute\n--\n-skipToIIS".to_string()
            }
            RunnerKind::CustomCmd => String::new(),
            RunnerKind::HustlerParity | RunnerKind::CustomExe => "-skipToIIS".to_string(),
        };
    }

    fn has_standard_template(&self) -> bool {
        let t = self.args_text.trim();
        t.is_empty()
            || t == "-skipToIIS"
            || t == "run\n{game_exe}\n--execute\n--\n-skipToIIS"
    }
}

#[derive(Debug, Clone)]
struct InspectModalState {
    runner_id: String,
    runner_name: String,
    loading: bool,
    record: Option<RunnerRecord>,
    spec: Option<ResolvedRunnerSpec>,
    error: Option<String>,
}

#[derive(Debug, Clone)]
struct RemoveConfirmState {
    id: String,
    name: String,
    is_active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum DownloadModalTab {
    #[default]
    Catalog,
    Custom,
}

#[derive(Debug, Clone)]
struct RunnerDownloadModalState {
    open: bool,
    tab: DownloadModalTab,
    loading_catalog: bool,
    fetching_releases: bool,
    fetching_target: Option<String>,
    catalog: Vec<RunnerCatalogEntry>,
    releases: BTreeMap<String, RunnerReleaseLookupResult>,
    selected_asset_idx: BTreeMap<String, usize>,
    system_profile: SystemNetProfile,
    threads_override: Option<u32>,
    default_install_root: String,
    custom_install_dir: String,
    set_active_after_install: bool,
    // Custom repo / direct archive tab
    custom_source_input: String,
    custom_display_name: String,
    custom_expected_sha256: String,
    custom_include_prereleases: bool,
    custom_release: Option<RunnerReleaseLookupResult>,
    custom_selected_asset: usize,
    // Live active download progress (75ms push events)
    active_download_id: Option<String>,
    active_progress: Option<DownloadProgressEvent>,
    last_error: Option<String>,
}

impl Default for RunnerDownloadModalState {
    fn default() -> Self {
        Self {
            open: false,
            tab: DownloadModalTab::Catalog,
            loading_catalog: false,
            fetching_releases: false,
            fetching_target: None,
            catalog: Vec::new(),
            releases: BTreeMap::new(),
            selected_asset_idx: BTreeMap::new(),
            system_profile: SystemNetProfile::detect(),
            threads_override: None,
            default_install_root: ".launcher\\runners".to_string(),
            custom_install_dir: String::new(),
            set_active_after_install: false,
            custom_source_input: String::new(),
            custom_display_name: String::new(),
            custom_expected_sha256: String::new(),
            custom_include_prereleases: false,
            custom_release: None,
            custom_selected_asset: 0,
            active_download_id: None,
            active_progress: None,
            last_error: None,
        }
    }
}

#[derive(Default)]
pub struct RunnersView {
    loaded: bool,
    loading: bool,
    scanning: bool,
    load_error: Option<String>,
    runners: Vec<RunnerRecord>,
    active_runner_id: String,
    active_spec: Option<ResolvedRunnerSpec>,
    last_scan_utc: Option<String>,
    scan_roots: Vec<String>,
    last_console_tier: Option<ConsoleTier>,

    search_query: String,
    filter: RunnerFilter,

    editor: Option<RunnerEditorState>,
    inspect: Option<InspectModalState>,
    remove_confirm: Option<RemoveConfirmState>,
    download_modal: RunnerDownloadModalState,
    screenshot_modal_applied: bool,
}

impl Default for RunnerFilter {
    fn default() -> Self {
        RunnerFilter::All
    }
}

impl RunnersView {
    fn trigger_list(&mut self, state: &SharedAppState, silent: bool) {
        if !silent {
            self.loading = true;
        }
        self.load_error = None;
        state
            .rpc
            .call("runners:list", "runners:list", json!({ "rescan": false }));
        state.rpc.call(
            "runners:active_spec",
            "runners:get_active_spec",
            json!({ "console": state.console_tier.as_str() }),
        );
        self.last_console_tier = Some(state.console_tier);
    }

    fn trigger_scan(&mut self, state: &SharedAppState) {
        self.scanning = true;
        self.load_error = None;
        state.rpc.call("runners:scan", "runners:scan", json!({}));
    }

    fn trigger_set_active(&mut self, state: &mut SharedAppState, runner_id: &str) {
        if state.is_game_running() {
            state.push_toast(
                BadgeTone::Gold,
                "Game Running",
                "Close Grand Theft Auto VI before switching active runners.",
            );
            return;
        }
        state.rpc.call(
            "runners:set_active",
            "runners:set_active",
            json!({ "runner_id": runner_id }),
        );
    }

    fn open_inspect(&mut self, state: &SharedAppState, runner: &RunnerRecord) {
        self.inspect = Some(InspectModalState {
            runner_id: runner.id.clone(),
            runner_name: runner.name.clone(),
            loading: true,
            record: Some(runner.clone()),
            spec: None,
            error: None,
        });
        state.rpc.call(
            "runners:inspect_id",
            "runners:inspect",
            json!({ "id": runner.id }),
        );
    }

    fn open_folder(&self, state: &SharedAppState, path: &str) {
        state.rpc.call(
            "runners:open_folder",
            "app:reveal_in_explorer",
            json!({ "path": path }),
        );
    }

    fn open_download_modal(&mut self, state: &SharedAppState) {
        self.download_modal.open = true;
        self.download_modal.loading_catalog = true;
        self.download_modal.last_error = None;
        state
            .rpc
            .call("runners:list_catalog", "runners:list_catalog", json!({}));
    }

    fn seed_download_screenshot_preview(&mut self) {
        self.download_modal.releases.insert(
            "larp-more-better".to_string(),
            RunnerReleaseLookupResult {
                catalog_id: "larp-more-better".to_string(),
                name: "larp-more-better".to_string(),
                ok: true,
                version: Some("v0.9.1".to_string()),
                release_url: Some(
                    "https://github.com/larp-more-better/larp-more-better/releases/tag/v0.9.1"
                        .to_string(),
                ),
                release_name: Some("larp-more-better v0.9.1".to_string()),
                published_at: Some("2026-12-25T18:00:00Z".to_string()),
                summary: Some(
                    "Improved Direct3D 12 barrier batching and shader pipeline stability."
                        .to_string(),
                ),
                assets: vec![ReleaseAsset {
                    name: "LarpMoreBetter-0.9.1.zip".to_string(),
                    download_url: "https://github.com/larp-more-better/larp-more-better/releases/download/v0.9.1/LarpMoreBetter-0.9.1.zip".to_string(),
                    size_bytes: 44_879_872,
                    sha256: Some(
                        "8f4c1a90e2b7d411c9a05ef1227b6a883f1d09c441e822a7b2c3d4e5f6a7b8c9"
                            .to_string(),
                    ),
                    is_checksum_file: false,
                    is_archive: true,
                }],
                recommended_asset: None,
                error: None,
            },
        );
        self.download_modal.releases.insert(
            "vodka".to_string(),
            RunnerReleaseLookupResult {
                catalog_id: "vodka".to_string(),
                name: "VODKA (skuza — gtahub.st mirror)".to_string(),
                ok: true,
                version: Some("v0.9.2".to_string()),
                release_url: Some("https://vodka.build/".to_string()),
                release_name: Some("VODKA v0.9.2".to_string()),
                published_at: Some("2026-12-24T22:00:00Z".to_string()),
                summary: Some(
                    "Standalone Windows x64 portable build with SHA256SUMS.txt verification."
                        .to_string(),
                ),
                assets: vec![ReleaseAsset {
                    name: "vodka-win64.zip".to_string(),
                    download_url: "https://git.gtahub.st/whwin/vodka/releases/download/v0.9.2/vodka-win64.zip".to_string(),
                    size_bytes: 40_265_318,
                    sha256: Some(
                        "a1b2c3d4e5f60718293a4b5c6d7e8f90123456789abcdef0123456789abcdef0"
                            .to_string(),
                    ),
                    is_checksum_file: false,
                    is_archive: true,
                }],
                recommended_asset: None,
                error: None,
            },
        );
    }

    fn apply_list_payload(&mut self, val: &Value, state: &mut SharedAppState) {
        self.active_runner_id = val
            .get("active_runner_id")
            .and_then(|v| v.as_str())
            .unwrap_or("builtin-hustler")
            .to_string();
        self.last_scan_utc = val
            .get("last_scan_utc")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        self.scan_roots = val
            .get("scan_roots")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        if let Some(arr) = val.get("runners") {
            if let Ok(list) = serde_json::from_value::<Vec<RunnerRecord>>(arr.clone()) {
                state.nav_badges.runners_count = Some(list.len());
                self.runners = list;
            }
        }
        if let Some(ar) = val.get("active_runner") {
            if !ar.is_null() {
                state.active_runner = Some(ar.clone());
            }
        }
        self.loaded = true;
        self.loading = false;
        self.scanning = false;
        self.load_error = None;

        // Support automated Wave 3C screenshot QA states
        if !self.screenshot_modal_applied {
            if let Some(st) = state.screenshot_state.clone() {
                self.screenshot_modal_applied = true;
                match st.as_str() {
                    "add_runner" => {
                        self.editor = Some(RunnerEditorState::new_add());
                    }
                    "runner_inspect" => {
                        if let Some(first) = self.runners.first().cloned() {
                            self.open_inspect(state, &first);
                        }
                    }
                    "download_runner" => {
                        self.open_download_modal(state);
                    }
                    _ => {}
                }
            }
        }

        // Wait until inspect or catalog finishes for modal screenshot states
        let waiting_inspect = state.screenshot_state.as_deref() == Some("runner_inspect")
            && self.inspect.as_ref().is_some_and(|i| i.loading);
        let waiting_download = state.screenshot_state.as_deref() == Some("download_runner")
            && self.download_modal.loading_catalog;
        if state.active_route == Route::Runners && !waiting_inspect && !waiting_download {
            state.view_ready_for_screenshot = true;
        }
    }

    fn active_record(&self) -> Option<&RunnerRecord> {
        self.runners
            .iter()
            .find(|r| r.active)
            .or_else(|| self.runners.iter().find(|r| r.id == self.active_runner_id))
            .or_else(|| self.runners.first())
    }
}

impl LauncherView for RunnersView {
    fn on_enter(&mut self, state: &mut SharedAppState) {
        self.trigger_list(state, self.loaded);
    }

    fn on_leave(&mut self, _state: &mut SharedAppState) {
        if self.editor.is_none() {
            self.inspect = None;
            self.remove_confirm = None;
        }
    }

    fn on_event(&mut self, event: &str, payload: &Value, state: &mut SharedAppState) {
        if event == "runners_changed" {
            if let Some(id) = payload.get("active_runner_id").and_then(|v| v.as_str()) {
                self.active_runner_id = id.to_string();
                for r in &mut self.runners {
                    r.active = r.id == self.active_runner_id;
                }
            }
            if let Some(spec_val) = payload.get("resolved_spec") {
                if let Ok(spec) = serde_json::from_value::<ResolvedRunnerSpec>(spec_val.clone()) {
                    self.active_spec = Some(spec);
                }
            }
            if self.loaded {
                self.trigger_list(state, true);
            }
        } else if event == "download_progress" {
            if let Ok(ev) = serde_json::from_value::<DownloadProgressEvent>(payload.clone()) {
                if ev.kind == DownloadKind::Runner {
                    let is_ours = self
                        .download_modal
                        .active_download_id
                        .as_deref()
                        .is_none_or(|id| id == ev.download_id);
                    if is_ours {
                        if ev.done {
                            self.download_modal.active_download_id = None;
                            if ev.ok {
                                let name = ev
                                    .result
                                    .as_ref()
                                    .and_then(|r| r.get("runner"))
                                    .and_then(|r| r.get("name"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or(&ev.label)
                                    .to_string();
                                let sha_note = if ev
                                    .result
                                    .as_ref()
                                    .and_then(|r| r.get("verified_expected_sha256"))
                                    .and_then(|v| v.as_bool())
                                    == Some(true)
                                {
                                    " (SHA-256 verified)"
                                } else {
                                    ""
                                };
                                state.push_toast(
                                    BadgeTone::Mint,
                                    "Runner Downloaded & Registered",
                                    format!(
                                        "{name}{sha_note} registered in .launcher/runners.json."
                                    ),
                                );
                                self.trigger_list(state, true);
                                if self.download_modal.open {
                                    state.rpc.call(
                                        "runners:list_catalog",
                                        "runners:list_catalog",
                                        json!({}),
                                    );
                                }
                            } else if ev.cancelled {
                                state.push_toast(
                                    BadgeTone::Gold,
                                    "Download Cancelled",
                                    format!("Cancelled {} and cleaned partial files.", ev.label),
                                );
                            } else if let Some(ref err) = ev.error {
                                self.download_modal.last_error = Some(err.clone());
                                state.push_toast(
                                    BadgeTone::Crimson,
                                    "Runner Download Failed",
                                    err.clone(),
                                );
                            }
                        }
                        self.download_modal.active_progress = Some(ev);
                    }
                }
            }
        }
    }

    fn on_rpc_response(&mut self, msg: &RpcResponseMsg, state: &mut SharedAppState) -> bool {
        if !msg.tag.starts_with("runners:") {
            return false;
        }
        match msg.tag.as_str() {
            "runners:list" => match &msg.result {
                Ok(val) => self.apply_list_payload(val, state),
                Err(err) => {
                    self.loading = false;
                    self.load_error = Some(err.message.clone());
                    if state.active_route == Route::Runners {
                        state.view_ready_for_screenshot = true;
                    }
                    state.push_toast(BadgeTone::Crimson, "Runners Load Failed", &err.message);
                }
            },
            "runners:scan" => match &msg.result {
                Ok(val) => {
                    self.apply_list_payload(val, state);
                    let total = self.runners.len();
                    let disc = val
                        .get("discovered_count")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    let healthy = val
                        .get("healthy_count")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(total as u64);
                    state.push_toast(
                        BadgeTone::Mint,
                        "Disk Rescan Complete",
                        format!("Found {total} runner(s) ({disc} auto-discovered, {healthy} ready)."),
                    );
                }
                Err(err) => {
                    self.scanning = false;
                    state.push_toast(BadgeTone::Crimson, "Rescan Failed", &err.message);
                }
            },
            "runners:active_spec" => {
                if let Ok(val) = &msg.result {
                    if let Some(spec_val) = val.get("spec") {
                        if let Ok(spec) =
                            serde_json::from_value::<ResolvedRunnerSpec>(spec_val.clone())
                        {
                            self.active_spec = Some(spec.clone());
                            state.active_runner_spec = Some(spec);
                        }
                    }
                    if let Some(runner_val) = val.get("runner") {
                        state.active_runner = Some(runner_val.clone());
                    }
                }
            }
            "runners:set_active" => match &msg.result {
                Ok(val) => {
                    if let Some(spec_val) = val.get("resolved_spec") {
                        if let Ok(spec) =
                            serde_json::from_value::<ResolvedRunnerSpec>(spec_val.clone())
                        {
                            let name = spec.runner_name.clone();
                            self.active_spec = Some(spec.clone());
                            state.active_runner_spec = Some(spec);
                            state.push_toast(
                                BadgeTone::Mint,
                                "Active Runner Updated",
                                format!("Play will now launch {name}."),
                            );
                        }
                    }
                    if let Some(ar) = val.get("active_runner") {
                        state.active_runner = Some(ar.clone());
                    }
                    self.trigger_list(state, true);
                }
                Err(err) => {
                    let tone = if err.code == crate::ipc::protocol::ErrorCode::Locked {
                        BadgeTone::Gold
                    } else {
                        BadgeTone::Crimson
                    };
                    state.push_toast(tone, "Switch Failed", &err.message);
                }
            },
            "runners:add_custom" => match &msg.result {
                Ok(val) => {
                    let added_name = val
                        .get("runner")
                        .and_then(|r| r.get("name"))
                        .and_then(|n| n.as_str())
                        .unwrap_or("Custom Runner")
                        .to_string();
                    self.editor = None;
                    state.push_toast(BadgeTone::Mint, "Custom Runner Added", added_name);
                    self.trigger_list(state, true);
                }
                Err(err) => {
                    if let Some(ed) = self.editor.as_mut() {
                        ed.saving = false;
                        ed.error = Some(err.message.clone());
                    }
                }
            },
            "runners:update_custom" => match &msg.result {
                Ok(val) => {
                    let updated_name = val
                        .get("runner")
                        .and_then(|r| r.get("name"))
                        .and_then(|n| n.as_str())
                        .unwrap_or("Runner")
                        .to_string();
                    self.editor = None;
                    state.push_toast(BadgeTone::Mint, "Runner Updated", updated_name);
                    self.trigger_list(state, true);
                }
                Err(err) => {
                    if let Some(ed) = self.editor.as_mut() {
                        ed.saving = false;
                        ed.error = Some(err.message.clone());
                    }
                }
            },
            "runners:remove_custom" => match &msg.result {
                Ok(_) => {
                    self.remove_confirm = None;
                    state.push_toast(
                        BadgeTone::Mint,
                        "Custom Runner Removed",
                        "Removed entry from .launcher/runners.json (no runner files deleted).",
                    );
                    self.trigger_list(state, true);
                }
                Err(err) => {
                    self.remove_confirm = None;
                    state.push_toast(BadgeTone::Crimson, "Remove Failed", &err.message);
                }
            },
            "runners:inspect_id" => {
                if let Some(ins) = self.inspect.as_mut() {
                    ins.loading = false;
                    match &msg.result {
                        Ok(val) => {
                            if let Some(rv) = val.get("runner") {
                                if let Ok(rec) = serde_json::from_value::<RunnerRecord>(rv.clone()) {
                                    ins.record = Some(rec);
                                }
                            }
                            if let Some(sv) = val.get("spec") {
                                if let Ok(sp) =
                                    serde_json::from_value::<ResolvedRunnerSpec>(sv.clone())
                                {
                                    ins.spec = Some(sp);
                                }
                            }
                            ins.error = None;
                        }
                        Err(err) => {
                            ins.error = Some(err.message.clone());
                        }
                    }
                }
                if state.screenshot_state.as_deref() == Some("runner_inspect") {
                    state.view_ready_for_screenshot = true;
                }
            }
            "runners:inspect_path" => match &msg.result {
                Ok(val) => {
                    if let Some(sug_val) = val.get("suggested_custom") {
                        if let Ok(sug) =
                            serde_json::from_value::<SuggestedCustomRunner>(sug_val.clone())
                        {
                            let detected_name = sug.name.clone();
                            let detected_kind = kind_meta(sug.kind).0;
                            if let Some(ed) = self.editor.as_mut() {
                                ed.apply_suggested(sug);
                            }
                            state.push_toast(
                                BadgeTone::Mint,
                                "Runner Detected",
                                format!("Auto-filled {detected_name} ({detected_kind})."),
                            );
                        }
                    }
                }
                Err(err) => {
                    if let Some(ed) = self.editor.as_mut() {
                        ed.error = Some(err.message.clone());
                    }
                    state.push_toast(BadgeTone::Gold, "Manual Setup Needed", &err.message);
                }
            },
            "runners:pick_detect_folder" | "runners:pick_detect_file" => {
                if let Ok(val) = &msg.result {
                    if let Some(picked) = val.get("path").and_then(|v| v.as_str()) {
                        if let Some(ed) = self.editor.as_mut() {
                            if msg.tag == "runners:pick_detect_folder" {
                                ed.root_dir = picked.to_string();
                                if ed.working_dir.is_empty() {
                                    ed.working_dir = picked.to_string();
                                }
                            } else {
                                ed.exe_path = picked.to_string();
                                if ed.root_dir.is_empty() {
                                    if let Some(parent) = std::path::Path::new(picked).parent() {
                                        let p = parent.display().to_string();
                                        ed.root_dir = p.clone();
                                        if ed.working_dir.is_empty() {
                                            ed.working_dir = p;
                                        }
                                    }
                                }
                            }
                        }
                        state.rpc.call(
                            "runners:inspect_path",
                            "runners:inspect",
                            json!({ "path": picked }),
                        );
                    }
                }
            }
            "runners:pick_root" => {
                if let Ok(val) = &msg.result {
                    if let Some(picked) = val.get("path").and_then(|v| v.as_str()) {
                        if let Some(ed) = self.editor.as_mut() {
                            ed.root_dir = picked.to_string();
                            if ed.working_dir.is_empty() {
                                ed.working_dir = picked.to_string();
                            }
                        }
                    }
                }
            }
            "runners:pick_exe" => {
                if let Ok(val) = &msg.result {
                    if let Some(picked) = val.get("path").and_then(|v| v.as_str()) {
                        if let Some(ed) = self.editor.as_mut() {
                            ed.exe_path = picked.to_string();
                        }
                    }
                }
            }
            "runners:pick_work" => {
                if let Ok(val) = &msg.result {
                    if let Some(picked) = val.get("path").and_then(|v| v.as_str()) {
                        if let Some(ed) = self.editor.as_mut() {
                            ed.working_dir = picked.to_string();
                        }
                    }
                }
            }
            "runners:open_folder" => {
                if let Err(err) = &msg.result {
                    state.push_toast(BadgeTone::Crimson, "Open Folder Failed", &err.message);
                }
            }
            "runners:list_catalog" => {
                self.download_modal.loading_catalog = false;
                match &msg.result {
                    Ok(val) => {
                        if let Some(sp) = val.get("system_profile") {
                            if let Ok(prof) = serde_json::from_value::<SystemNetProfile>(sp.clone())
                            {
                                self.download_modal.system_profile = prof;
                            }
                        }
                        self.download_modal.threads_override = val
                            .get("threads_override")
                            .and_then(|v| v.as_u64())
                            .map(|n| n as u32);
                        if let Some(def) = val.get("default_install_root").and_then(|v| v.as_str())
                        {
                            self.download_modal.default_install_root = def.to_string();
                        }
                        if let Some(arr) = val.get("entries") {
                            if let Ok(list) =
                                serde_json::from_value::<Vec<RunnerCatalogEntry>>(arr.clone())
                            {
                                self.download_modal.catalog = list;
                            }
                        }
                        self.download_modal.last_error = None;
                        if state.screenshot_state.as_deref() == Some("download_runner") {
                            self.seed_download_screenshot_preview();
                            state.view_ready_for_screenshot = true;
                        }
                    }
                    Err(err) => {
                        self.download_modal.last_error = Some(err.message.clone());
                        if state.screenshot_state.as_deref() == Some("download_runner") {
                            state.view_ready_for_screenshot = true;
                        }
                    }
                }
            }
            "runners:fetch_releases" | "runners:fetch_custom_release" => {
                self.download_modal.fetching_releases = false;
                self.download_modal.fetching_target = None;
                match &msg.result {
                    Ok(val) => {
                        if let Some(sp) = val.get("system_profile") {
                            if let Ok(prof) = serde_json::from_value::<SystemNetProfile>(sp.clone())
                            {
                                self.download_modal.system_profile = prof;
                            }
                        }
                        if let Some(arr) = val.get("results") {
                            if let Ok(list) = serde_json::from_value::<
                                Vec<RunnerReleaseLookupResult>,
                            >(arr.clone())
                            {
                                let ok_cnt = list.iter().filter(|r| r.ok).count();
                                if msg.tag == "runners:fetch_custom_release" {
                                    if let Some(first) = list.into_iter().next() {
                                        if let Some(ref e) = first.error {
                                            self.download_modal.last_error = Some(e.clone());
                                        } else {
                                            self.download_modal.last_error = None;
                                        }
                                        self.download_modal.custom_selected_asset = 0;
                                        self.download_modal.custom_release = Some(first);
                                    }
                                } else {
                                    let total = list.len();
                                    for item in list {
                                        self.download_modal
                                            .selected_asset_idx
                                            .entry(item.catalog_id.clone())
                                            .or_insert(0);
                                        self.download_modal
                                            .releases
                                            .insert(item.catalog_id.clone(), item);
                                    }
                                    let threads = val
                                        .get("threads_used")
                                        .and_then(|v| v.as_u64())
                                        .unwrap_or(1);
                                    state.push_toast(
                                        if ok_cnt > 0 {
                                            BadgeTone::Mint
                                        } else {
                                            BadgeTone::Gold
                                        },
                                        "Release Probe Complete",
                                        format!(
                                            "Fetched {ok_cnt}/{total} runner feeds using {threads} parallel thread(s)."
                                        ),
                                    );
                                }
                            }
                        }
                    }
                    Err(err) => {
                        self.download_modal.last_error = Some(err.message.clone());
                        state.push_toast(BadgeTone::Crimson, "Release Fetch Failed", &err.message);
                    }
                }
            }
            "runners:download_runner" => match &msg.result {
                Ok(val) => {
                    if let Some(dl_id) = val.get("download_id").and_then(|v| v.as_str()) {
                        self.download_modal.active_download_id = Some(dl_id.to_string());
                        self.download_modal.last_error = None;
                    }
                }
                Err(err) => {
                    self.download_modal.active_download_id = None;
                    self.download_modal.last_error = Some(err.message.clone());
                    state.push_toast(BadgeTone::Crimson, "Download Rejected", &err.message);
                }
            },
            "runners:cancel_download" => {
                if let Err(err) = &msg.result {
                    state.push_toast(BadgeTone::Gold, "Cancel Notice", &err.message);
                }
            }
            "runners:set_download_threads" => {
                if let Ok(val) = &msg.result {
                    self.download_modal.threads_override = val
                        .get("threads_override")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as u32);
                    if let Some(sp) = val.get("system_profile") {
                        if let Ok(prof) = serde_json::from_value::<SystemNetProfile>(sp.clone()) {
                            self.download_modal.system_profile = prof;
                        }
                    }
                }
            }
            "runners:pick_download_dir" => {
                if let Ok(val) = &msg.result {
                    if let Some(picked) = val.get("path").and_then(|v| v.as_str()) {
                        self.download_modal.custom_install_dir = picked.to_string();
                    }
                }
            }
            _ => return false,
        }
        true
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        // Keep active spec synced if console tier switched while viewing Runners
        if self.loaded && self.last_console_tier != Some(state.console_tier) {
            self.last_console_tier = Some(state.console_tier);
            state.rpc.call(
                "runners:active_spec",
                "runners:get_active_spec",
                json!({ "console": state.console_tier.as_str() }),
            );
        }

        let running = state.is_game_running();

        ScrollArea::vertical()
            .id_salt("runners_view_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // 1. Header Row
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            RichText::new("Runners")
                                .font(theme::font_display(22.0))
                                .color(theme::text_primary()),
                        );
                        ui.label(
                            RichText::new(
                                "Switch between Hustler (CoinTosser), VODKA, LarpCity / larp, or custom runner builds without modifying external folders.",
                            )
                            .font(theme::font_body(12.5))
                            .color(theme::text_secondary()),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::gradient_cta_button(
                            ui,
                            "+ Add Custom Runner",
                            None,
                            Vec2::new(166.0, 34.0),
                            true,
                        )
                        .clicked()
                        {
                            self.editor = Some(RunnerEditorState::new_add());
                        }
                        ui.add_space(4.0);
                        if ui
                            .add(accent_btn_widget("Download Runner", BadgeTone::Teal))
                            .clicked()
                        {
                            self.open_download_modal(state);
                        }
                        ui.add_space(4.0);
                        let scan_lbl = if self.scanning {
                            "Scanning..."
                        } else {
                            "Rescan Disk"
                        };
                        if ui
                            .add_enabled(!self.scanning, secondary_btn_widget(scan_lbl))
                            .clicked()
                        {
                            self.trigger_scan(state);
                        }
                    });
                });

                ui.add_space(12.0);

                if self.loading && !self.loaded {
                    widgets::surface_card(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        widgets::loading_spinner_row(ui, "Scanning GTA VI runners on disk...");
                    });
                    return;
                }

                if let Some(err) = self.load_error.clone() {
                    if !self.loaded {
                        if widgets::callout_banner(
                            ui,
                            BadgeTone::Crimson,
                            "Failed to Load Runners",
                            &err,
                            Some("Retry"),
                        ) {
                            self.trigger_list(state, false);
                        }
                        return;
                    }
                }

                // Snapshot active runner & builtin ID to avoid borrow conflicts during UI callbacks
                let active_runner = self.active_record().cloned();
                let builtin_id = self
                    .runners
                    .iter()
                    .find(|r| r.is_builtin)
                    .map(|r| r.id.clone());

                // 2. External Runner Scope Notice Banner (#35.5 / #36.5)
                if let Some(ref active) = active_runner {
                    if !active.is_builtin {
                        if let Some(ref notice) = active.scope_notice {
                            let act_lbl = if builtin_id.is_some() && !running {
                                Some("Switch Back to Hustler")
                            } else {
                                None
                            };
                            if widgets::callout_banner(
                                ui,
                                BadgeTone::Teal,
                                "External Runner Scope Notice",
                                notice,
                                act_lbl,
                            ) {
                                if let Some(ref bid) = builtin_id {
                                    self.trigger_set_active(state, bid);
                                }
                            }
                            ui.add_space(10.0);
                        }
                    }
                }

                // 3. Active Runner Hero Card
                if let Some(ref active) = active_runner {
                    self.render_hero_card(ui, state, active, running);
                    ui.add_space(12.0);
                }

                // 4. Search & Filter Toolbar
                self.render_toolbar(ui);
                ui.add_space(12.0);

                // 5. Filtered Runner Cards Grid (2 columns on >= 860px, 1 column below)
                self.render_runner_grid(ui, state, running);

                ui.add_space(12.0);
            });

        // 6. Native Modal Dialogs (Inspect SHA-256, Add/Edit/Override Custom, Remove Confirm, Download Runner)
        let ctx = ui.ctx().clone();
        self.render_inspect_modal(&ctx, state, running);
        self.render_editor_modal(&ctx, state, running);
        self.render_remove_confirm_modal(&ctx, state);
        self.render_download_modal(&ctx, state, running);
    }
}

impl RunnersView {
    fn render_hero_card(
        &mut self,
        ui: &mut Ui,
        state: &mut SharedAppState,
        active: &RunnerRecord,
        running: bool,
    ) {
        let mut clicked_play = false;
        let mut clicked_console = false;
        let mut clicked_inspect = false;
        let mut clicked_edit = false;
        let mut clicked_open_folder = false;
        let mut copied_cmd: Option<String> = None;

        let cmd_text = if let Some(ref spec) = self.active_spec {
            format_command_line(&spec.executable.display().to_string(), &spec.args)
        } else {
            format_command_line(&active.exe_path, &active.args)
        };

        let outer_avail = ui.available_width();
        let card_inner_w = (outer_avail - 36.0).max(580.0);
        let action_col_w = 204.0_f32;
        let gap = 14.0_f32;
        let wide = card_inner_w >= 640.0;
        let main_w = if wide {
            (card_inner_w - action_col_w - gap).max(360.0)
        } else {
            card_inner_w
        };

        let frame = Frame::new()
            .fill(theme::bg_surface_2())
            .stroke(Stroke::new(1.2, theme::border_pink_glow()))
            .corner_radius(CornerRadius::same(theme::RADIUS_LG))
            .inner_margin(Margin::symmetric(18, 16));

        let resp = frame.show(ui, |ui| {
            ui.set_width(card_inner_w);
            ui.set_max_width(card_inner_w);

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;

                // Left Info Column (strictly bounded to `main_w` so right CTA stack never clips!)
                ui.allocate_ui_with_layout(
                    Vec2::new(main_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(main_w);
                        ui.set_max_width(main_w);

                        // Top badge strip (exact galley-measured row wrap)
                        let (kl, kt) = kind_meta(active.kind);
                        let (sl, st) = source_meta(active.source);
                        let (stl, stt) = status_meta(active.status);
                        let (dl, dt) = data_mode_badge(active.data_dir_mode, active.is_builtin);
                        let mut top_pills: Vec<(&str, BadgeTone)> = vec![
                            ("ACTIVE RUNNER", BadgeTone::Mint),
                            (kl, kt),
                            (sl, st),
                            (stl, stt),
                            (dl, dt),
                        ];
                        if active.interactive_console {
                            top_pills.push(("Interactive Console", BadgeTone::Gold));
                        }
                        render_pill_rows(ui, &top_pills, main_w);

                        ui.add_space(6.0);

                        // Title + non-duplicate version pill
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(&active.name)
                                    .font(theme::font_display(19.0))
                                    .color(theme::text_primary()),
                            );
                            if let Some(ref ver) = active.version_label {
                                if !active.name.contains(ver.as_str()) {
                                    widgets::pill_badge(ui, ver, BadgeTone::Gold);
                                }
                            }
                        });

                        ui.add_space(8.0);

                        // Recessed 2x2 metadata grid (strictly bounded to `box_inner_w`)
                        let box_inner_w = (main_w - 24.0).max(200.0);
                        Frame::new()
                            .fill(theme::bg_input())
                            .stroke(Stroke::new(1.0, theme::border_subtle()))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(12, 9))
                            .show(ui, |ui| {
                                ui.set_width(box_inner_w);
                                ui.set_max_width(box_inner_w);
                                let half_w = ((box_inner_w - 14.0) * 0.5).max(120.0);

                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 14.0;
                                    meta_cell(ui, half_w, "EXECUTABLE", &active.exe_path);
                                    meta_cell(ui, half_w, "WORKING DIRECTORY", &active.working_dir);
                                });
                                ui.add_space(6.0);
                                let fp_text = if active.exe_fingerprint.exists {
                                    format!(
                                        "{}  ({})",
                                        active.exe_fingerprint.file_name,
                                        format_bytes(active.exe_fingerprint.size_bytes)
                                    )
                                } else {
                                    "Not built / missing on disk".to_string()
                                };
                                let policy_text = if active.kind == RunnerKind::HustlerParity {
                                    "HustlerBaseline (PLAY.cmd parity)"
                                } else {
                                    "MinimalPlusOverrides (isolated LARP_*)"
                                };
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 14.0;
                                    meta_cell(ui, half_w, "BINARY FOOTPRINT", &fp_text);
                                    meta_cell(ui, half_w, "ENV POLICY", policy_text);
                                });
                            });

                        ui.add_space(7.0);

                        // ARGV Command Preview Strip (strictly bounded to `argv_inner_w`)
                        let argv_inner_w = (main_w - 20.0).max(200.0);
                        Frame::new()
                            .fill(theme::bg_input())
                            .stroke(Stroke::new(1.0, theme::border_subtle()))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width(argv_inner_w);
                                ui.set_max_width(argv_inner_w);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("ARGV")
                                            .font(theme::font_semibold(10.5))
                                            .color(theme::accent_teal()),
                                    );
                                    let text_budget = (argv_inner_w - 110.0).max(120.0);
                                    let max_chars = (text_budget / 7.2).max(18.0) as usize;
                                    let preview = truncate_middle_or_end(&cmd_text, max_chars);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(text_budget, 18.0),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.set_max_width(text_budget);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(preview)
                                                        .font(theme::font_mono(11.2))
                                                        .color(theme::text_secondary()),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(&cmd_text);
                                        },
                                    );
                                    ui.with_layout(
                                        Layout::right_to_left(Align::Center),
                                        |ui| {
                                            if widgets::ghost_button(ui, "Copy").clicked() {
                                                copied_cmd = Some(cmd_text.clone());
                                            }
                                        },
                                    );
                                });
                            });

                        ui.add_space(7.0);

                        // Capability Chips (exact galley-measured row wrap within `main_w`)
                        render_capability_chips(ui, &active.capabilities, main_w);
                    },
                );

                // Right Action Stack (always fits 100% inside Hero Card at 1280x800!)
                if wide {
                    ui.allocate_ui_with_layout(
                        Vec2::new(action_col_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(action_col_w);
                            ui.set_max_width(action_col_w);
                            ui.spacing_mut().item_spacing.y = 8.0;
                            if running {
                                if ui
                                    .add_sized(
                                        Vec2::new(action_col_w, 42.0),
                                        accent_btn_widget("Game Active - Logs", BadgeTone::Pink),
                                    )
                                    .clicked()
                                {
                                    clicked_console = true;
                                }
                            } else {
                                let sub = Some(state.console_tier.display_name());
                                let play_resp = widgets::gradient_cta_button(
                                    ui,
                                    "PLAY GTA VI",
                                    sub,
                                    Vec2::new(action_col_w, 44.0),
                                    active.ready,
                                );
                                if play_resp.clicked() && active.ready {
                                    clicked_play = true;
                                }
                            }

                            if ui
                                .add_sized(
                                    Vec2::new(action_col_w, 32.0),
                                    accent_btn_widget("Inspect SHA-256 & Spec", BadgeTone::Teal),
                                )
                                .clicked()
                            {
                                clicked_inspect = true;
                            }

                            let edit_lbl = if active.source == RunnerSource::Custom {
                                "Edit Runner"
                            } else {
                                "Configure Overrides"
                            };
                            if ui
                                .add_enabled_ui(!running, |ui| {
                                    ui.add_sized(
                                        Vec2::new(action_col_w, 32.0),
                                        secondary_btn_widget(edit_lbl),
                                    )
                                })
                                .inner
                                .clicked()
                            {
                                clicked_edit = true;
                            }

                            if ui
                                .add_sized(
                                    Vec2::new(action_col_w, 28.0),
                                    ghost_btn_widget("Open Runner Folder"),
                                )
                                .clicked()
                            {
                                clicked_open_folder = true;
                            }
                        },
                    );
                }
            });
        });

        // Paint crisp 3px VI Sunset top accent strip over the hero card
        let r = resp.response.rect;
        paint_top_sunset_bar(ui.painter(), r);

        if let Some(cmd) = copied_cmd {
            ui.ctx().copy_text(cmd);
            state.push_toast(BadgeTone::Mint, "Command Copied", "Copied resolved ARGV to clipboard.");
        }
        if clicked_play {
            state.request_launch(LaunchMode::Normal);
        }
        if clicked_console {
            state.console_drawer.open = true;
        }
        if clicked_inspect {
            self.open_inspect(state, active);
        }
        if clicked_edit {
            let mode = if active.source == RunnerSource::Custom {
                EditorMode::EditCustom
            } else {
                EditorMode::Override
            };
            self.editor = Some(RunnerEditorState::from_record(mode, active));
        }
        if clicked_open_folder {
            self.open_folder(state, &active.root_dir);
        }
    }

    fn render_toolbar(&mut self, ui: &mut Ui) {
        let count_all = self.runners.len();
        let count_disc = self
            .runners
            .iter()
            .filter(|r| r.source == RunnerSource::Discovered)
            .count();
        let count_custom = self
            .runners
            .iter()
            .filter(|r| r.source == RunnerSource::Custom)
            .count();
        let count_ready = self.runners.iter().filter(|r| r.ready).count();

        Frame::new()
            .fill(theme::bg_surface_1())
            .stroke(Stroke::new(1.0, theme::border_subtle()))
            .corner_radius(CornerRadius::same(theme::RADIUS_MD))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);

                    ui.add(
                        TextEdit::singleline(&mut self.search_query)
                            .hint_text("Search runners, versions, paths, tags...")
                            .desired_width(230.0),
                    );

                    let pills = [
                        (RunnerFilter::All, format!("All ({count_all})")),
                        (RunnerFilter::Builtin, "Built-in".to_string()),
                        (
                            RunnerFilter::Discovered,
                            format!("Auto-Discovered ({count_disc})"),
                        ),
                        (RunnerFilter::Custom, format!("Custom ({count_custom})")),
                        (RunnerFilter::Ready, format!("Ready ({count_ready})")),
                    ];

                    for (f, label) in pills {
                        let selected = self.filter == f;
                        let fill = if selected {
                            theme::with_alpha(theme::accent_pink(), 48)
                        } else {
                            theme::bg_surface_2()
                        };
                        let stroke = if selected {
                            Stroke::new(1.0, theme::accent_pink())
                        } else {
                            Stroke::new(1.0, theme::border_subtle())
                        };
                        let txt_col = if selected {
                            theme::text_primary()
                        } else {
                            theme::text_secondary()
                        };
                        let btn = egui::Button::new(
                            RichText::new(label)
                                .font(theme::font_semibold(11.5))
                                .color(txt_col),
                        )
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(14));
                        if ui.add(btn).clicked() {
                            self.filter = f;
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let ts = self
                            .last_scan_utc
                            .as_deref()
                            .map(format_short_timestamp)
                            .unwrap_or_else(|| "Not scanned".to_string());
                        let lbl = ui.label(
                            RichText::new(format!("Scanned: {ts}"))
                                .font(theme::font_body(11.5))
                                .color(theme::text_muted()),
                        );
                        if !self.scan_roots.is_empty() {
                            lbl.on_hover_text(format!(
                                "Scan roots:\n{}",
                                self.scan_roots.join("\n")
                            ));
                        }
                    });
                });
            });
    }

    fn render_runner_grid(&mut self, ui: &mut Ui, state: &mut SharedAppState, running: bool) {
        let q = self.search_query.trim().to_ascii_lowercase();
        let filtered: Vec<RunnerRecord> = self
            .runners
            .iter()
            .filter(|r| {
                match self.filter {
                    RunnerFilter::All => true,
                    RunnerFilter::Builtin => r.source == RunnerSource::Builtin,
                    RunnerFilter::Discovered => r.source == RunnerSource::Discovered,
                    RunnerFilter::Custom => r.source == RunnerSource::Custom,
                    RunnerFilter::Ready => r.ready,
                }
            })
            .filter(|r| {
                if q.is_empty() {
                    return true;
                }
                r.name.to_ascii_lowercase().contains(&q)
                    || r.root_dir.to_ascii_lowercase().contains(&q)
                    || r.exe_path.to_ascii_lowercase().contains(&q)
                    || r.version_label
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&q)
                    || r.notes
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&q)
                    || r.tags.iter().any(|t| t.to_ascii_lowercase().contains(&q))
            })
            .cloned()
            .collect();

        if filtered.is_empty() {
            let desc = if !q.is_empty() {
                format!("No runner matched \"{}\". Clear your search or rescan disk.", self.search_query)
            } else {
                "No runners in this category yet. Rescan disk or add a custom runner folder/executable.".to_string()
            };
            if widgets::empty_state(ui, "No Matching Runners", &desc, Some("+ Add Custom Runner")) {
                self.editor = Some(RunnerEditorState::new_add());
            }
            return;
        }

        let gap = 12.0_f32;
        let avail_w = ui.available_width();
        let cols = if avail_w >= 860.0 { 2 } else { 1 };
        let card_w = if cols == 2 {
            ((avail_w - gap) * 0.5).floor().max(380.0)
        } else {
            avail_w
        };

        for chunk in filtered.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for runner in chunk {
                    ui.allocate_ui_with_layout(
                        Vec2::new(card_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_min_width(card_w);
                            ui.set_max_width(card_w);
                            self.render_runner_card(ui, state, runner, running, card_w);
                        },
                    );
                }
            });
            ui.add_space(12.0);
        }
    }

    fn render_runner_card(
        &mut self,
        ui: &mut Ui,
        state: &mut SharedAppState,
        runner: &RunnerRecord,
        running: bool,
        card_w: f32,
    ) {
        let mut act_set_active = false;
        let mut act_inspect = false;
        let mut act_edit = false;
        let mut act_duplicate = false;
        let mut act_open_folder = false;
        let mut act_remove = false;

        let edit_blocked = runner.active && running;

        let stroke = if runner.active {
            Stroke::new(1.2, theme::with_alpha(theme::accent_teal(), 160))
        } else {
            Stroke::new(1.0, theme::border_subtle())
        };

        let frame = Frame::new()
            .fill(theme::bg_surface_1())
            .stroke(stroke)
            .corner_radius(CornerRadius::same(theme::RADIUS_MD))
            .inner_margin(Margin::same(14));

        let resp = frame.show(ui, |ui| {
            ui.set_min_width(card_w - 28.0);
            ui.set_max_width(card_w - 28.0);

            // Header: Name + Version + Active pill
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                        ui.label(
                            RichText::new(&runner.name)
                                .font(theme::font_semibold(15.0))
                                .color(theme::text_primary()),
                        );
                        if let Some(ref ver) = runner.version_label {
                            if !runner.name.contains(ver.as_str()) {
                                widgets::pill_badge(ui, ver, BadgeTone::Neutral);
                            }
                        }
                    });
                });
                if runner.active {
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        widgets::pill_badge(ui, "Active", BadgeTone::Mint);
                    });
                }
            });

            ui.add_space(4.0);

            // Pills row (exact galley-measured row wrap)
            let inner_w = (card_w - 28.0).max(260.0);
            let (kl, kt) = kind_meta(runner.kind);
            let (sl, st) = source_meta(runner.source);
            let (stl, stt) = status_meta(runner.status);
            let (dl, dt) = data_mode_badge(runner.data_dir_mode, runner.is_builtin);
            let mut card_pills: Vec<(&str, BadgeTone)> =
                vec![(kl, kt), (sl, st), (stl, stt), (dl, dt)];
            if runner.interactive_console {
                card_pills.push(("Interactive .cmd", BadgeTone::Gold));
            }
            render_pill_rows(ui, &card_pills, inner_w);

            ui.add_space(8.0);

            // Recessed path + binary size box
            Frame::new()
                .fill(theme::bg_input())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let max_chars = ((ui.available_width() - 80.0) / 6.9).max(20.0) as usize;

                    ui.horizontal(|ui| {
                        let exe_short = truncate_middle_or_end(&runner.exe_path, max_chars);
                        ui.label(
                            RichText::new(exe_short)
                                .font(theme::font_mono(11.2))
                                .color(theme::text_secondary()),
                        )
                        .on_hover_text(&runner.exe_path);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let sz = if runner.exe_fingerprint.exists {
                                format_bytes(runner.exe_fingerprint.size_bytes)
                            } else {
                                "Missing".to_string()
                            };
                            ui.label(
                                RichText::new(sz)
                                    .font(theme::font_mono(10.8))
                                    .color(theme::text_muted()),
                            );
                        });
                    });

                    if let Some(ref dll) = runner.companion_dll {
                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            let label = format!("{}  ({})", dll.file_name, runner.root_dir);
                            let short = truncate_middle_or_end(&label, max_chars);
                            ui.label(
                                RichText::new(short)
                                    .font(theme::font_mono(10.8))
                                    .color(theme::text_muted()),
                            )
                            .on_hover_text(&dll.path);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format_bytes(dll.size_bytes))
                                        .font(theme::font_mono(10.5))
                                        .color(theme::text_muted()),
                                );
                            });
                        });
                    }
                });

            ui.add_space(7.0);

            // Capabilities chips (exact galley-measured row wrap within `inner_w`)
            render_capability_chips(ui, &runner.capabilities, inner_w);

            // Notes
            if let Some(ref note) = runner.notes {
                if !note.trim().is_empty() {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(note)
                            .font(theme::font_body(12.0))
                            .color(theme::text_secondary()),
                    );
                }
            }

            // Warnings
            if !runner.warnings.is_empty() {
                ui.add_space(6.0);
                for w in &runner.warnings {
                    Frame::new()
                        .fill(BadgeTone::Gold.fill())
                        .stroke(Stroke::new(1.0, BadgeTone::Gold.border()))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(
                                RichText::new(format!("[!] {w}"))
                                    .font(theme::font_body(11.5))
                                    .color(theme::accent_gold()),
                            );
                        });
                }
            }

            // Tags (exact galley-measured row wrap within `inner_w`)
            if !runner.tags.is_empty() {
                ui.add_space(5.0);
                render_tag_chips(ui, &runner.tags, inner_w);
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);

            // Footer Actions
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if runner.active {
                    ui.add_enabled(false, accent_btn_widget("Active", BadgeTone::Teal));
                } else {
                    let set_resp = ui.add_enabled(
                        !running,
                        accent_btn_widget("Set Active", BadgeTone::Pink),
                    );
                    if set_resp.clicked() {
                        act_set_active = true;
                    }
                }

                if widgets::secondary_button(ui, "Inspect").clicked() {
                    act_inspect = true;
                }

                let edit_lbl = if runner.source == RunnerSource::Custom {
                    "Edit"
                } else {
                    "Overrides"
                };
                if ui
                    .add_enabled(!edit_blocked, ghost_btn_widget(edit_lbl))
                    .clicked()
                {
                    act_edit = true;
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if runner.source == RunnerSource::Custom {
                        if ui
                            .add_enabled(
                                !edit_blocked,
                                accent_btn_widget("Remove", BadgeTone::Crimson),
                            )
                            .clicked()
                        {
                            act_remove = true;
                        }
                    }
                    if widgets::ghost_button(ui, "Folder").clicked() {
                        act_open_folder = true;
                    }
                    if widgets::ghost_button(ui, "Clone").clicked() {
                        act_duplicate = true;
                    }
                });
            });
        });

        // Active runner left teal accent bar
        if runner.active {
            let r = resp.response.rect;
            let bar = Rect::from_min_max(
                Pos2::new(r.left() + 1.0, r.top() + 8.0),
                Pos2::new(r.left() + 4.0, r.bottom() - 8.0),
            );
            ui.painter()
                .rect_filled(bar, CornerRadius::same(2), theme::accent_teal());
        }

        if act_set_active {
            self.trigger_set_active(state, &runner.id);
        }
        if act_inspect {
            self.open_inspect(state, runner);
        }
        if act_edit {
            let mode = if runner.source == RunnerSource::Custom {
                EditorMode::EditCustom
            } else {
                EditorMode::Override
            };
            self.editor = Some(RunnerEditorState::from_record(mode, runner));
        }
        if act_duplicate {
            self.editor = Some(RunnerEditorState::from_record(EditorMode::Duplicate, runner));
        }
        if act_open_folder {
            self.open_folder(state, &runner.root_dir);
        }
        if act_remove {
            self.remove_confirm = Some(RemoveConfirmState {
                id: runner.id.clone(),
                name: runner.name.clone(),
                is_active: runner.active,
            });
        }
    }

    fn render_inspect_modal(
        &mut self,
        ctx: &egui::Context,
        state: &mut SharedAppState,
        running: bool,
    ) {
        let Some(ins) = self.inspect.clone() else {
            return;
        };

        let mut close_now = false;
        let mut activate_id: Option<String> = None;
        let mut open_folder_path: Option<String> = None;
        let mut copied_sha: Option<String> = None;

        // Dimmed backdrop
        render_modal_backdrop(ctx, "runners_inspect_backdrop");

        Window::new("Inspect Runner")
            .id(Id::unique("runners_inspect_modal"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .fade_in(false)
            .frame(Frame::window(&ctx.style_of(egui::Theme::Dark)).fill(theme::bg_surface_1()))
            .fixed_size(Vec2::new(680.0, 580.0))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(Order::Foreground)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            RichText::new(format!("Inspect Runner - {}", ins.runner_name))
                                .font(theme::font_display(17.0))
                                .color(theme::text_primary()),
                        );
                        ui.label(
                            RichText::new("Deep Read-Only Fingerprint (On-Demand SHA-256) & Resolved Launch Specification")
                                .font(theme::font_body(12.0))
                                .color(theme::text_muted()),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        if widgets::ghost_button(ui, "X").clicked() {
                            close_now = true;
                        }
                    });
                });
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(8.0);

                if ins.loading {
                    widgets::loading_spinner_row(ui, "Computing SHA-256 binary fingerprint...");
                } else if let Some(ref err) = ins.error {
                    widgets::callout_banner(ui, BadgeTone::Crimson, "Inspect Failed", err, None);
                } else {
                    ScrollArea::vertical()
                        .id_salt("runners_inspect_scroll")
                        .max_height(455.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let content_w = (ui.available_width() - 12.0).max(500.0);
                            ui.set_max_width(content_w);
                            if let Some(ref rec) = ins.record {
                                // 1. Executable Fingerprint
                                widgets::surface_card(ui, |ui| {
                                    ui.set_min_width(content_w - 28.0);
                                    ui.set_max_width(content_w - 28.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Executable Fingerprint")
                                                .font(theme::font_semibold(13.5))
                                                .color(theme::text_primary()),
                                        );
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            let sz = if rec.exe_fingerprint.exists {
                                                format_bytes(rec.exe_fingerprint.size_bytes)
                                            } else {
                                                "Missing".to_string()
                                            };
                                            widgets::pill_badge(
                                                ui,
                                                &sz,
                                                if rec.exe_fingerprint.exists {
                                                    BadgeTone::Teal
                                                } else {
                                                    BadgeTone::Crimson
                                                },
                                            );
                                        });
                                    });
                                    ui.add_space(6.0);
                                    kv_row(ui, "File Path", &rec.exe_fingerprint.path);
                                    kv_row(
                                        ui,
                                        "Modified",
                                        rec.exe_fingerprint
                                            .modified_utc
                                            .as_deref()
                                            .map(format_short_timestamp)
                                            .as_deref()
                                            .unwrap_or("-"),
                                    );
                                    if let Some(ref sha) = rec.exe_fingerprint.sha256 {
                                        ui.add_space(4.0);
                                        if render_sha_box(ui, sha) {
                                            copied_sha = Some(sha.clone());
                                        }
                                    }
                                });

                                // 2. Companion DLL
                                if let Some(ref dll) = rec.companion_dll {
                                    ui.add_space(8.0);
                                    widgets::surface_card(ui, |ui| {
                                        ui.set_min_width(content_w - 28.0);
                                        ui.set_max_width(content_w - 28.0);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "Companion Library ({})",
                                                    dll.file_name
                                                ))
                                                .font(theme::font_semibold(13.5))
                                                .color(theme::text_primary()),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    widgets::pill_badge(
                                                        ui,
                                                        &format_bytes(dll.size_bytes),
                                                        BadgeTone::Violet,
                                                    );
                                                },
                                            );
                                        });
                                        ui.add_space(6.0);
                                        kv_row(ui, "Path", &dll.path);
                                        if let Some(ref sha) = dll.sha256 {
                                            ui.add_space(4.0);
                                            if render_sha_box(ui, sha) {
                                                copied_sha = Some(sha.clone());
                                            }
                                        }
                                    });
                                }
                            }

                            // 3. Resolved Launch Specification
                            if let Some(ref spec) = ins.spec {
                                ui.add_space(8.0);
                                widgets::surface_card(ui, |ui| {
                                    ui.set_min_width(content_w - 28.0);
                                    ui.set_max_width(content_w - 28.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Resolved Launch Specification")
                                                .font(theme::font_semibold(13.5))
                                                .color(theme::text_primary()),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                let (lbl, tone) = match spec.env_policy {
                                                    EnvPolicy::HustlerBaseline => {
                                                        ("Hustler Baseline", BadgeTone::Pink)
                                                    }
                                                    EnvPolicy::MinimalPlusOverrides => {
                                                        ("Minimal + Overrides", BadgeTone::Teal)
                                                    }
                                                };
                                                widgets::pill_badge(ui, lbl, tone);
                                            },
                                        );
                                    });
                                    ui.add_space(6.0);
                                    kv_row(ui, "Spawn Binary", &spec.executable.display().to_string());
                                    kv_row(ui, "Working Dir", &spec.working_dir.display().to_string());
                                    kv_row(ui, "Data Dir", &spec.data_dir.display().to_string());
                                    kv_row(ui, "Cache Dir", &spec.cache_dir.display().to_string());
                                    kv_row(ui, "Captured Logs", &spec.logs_dir.display().to_string());

                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        widgets::pill_badge(
                                            ui,
                                            if spec.acquire_hustler_playing_lock {
                                                "Hustler playing lock"
                                            } else {
                                                "No external lockfile"
                                            },
                                            if spec.acquire_hustler_playing_lock {
                                                BadgeTone::Mint
                                            } else {
                                                BadgeTone::Teal
                                            },
                                        );
                                        widgets::pill_badge(
                                            ui,
                                            if spec.supports_full_vanilla_swap {
                                                "Full Vanilla Ready"
                                            } else {
                                                "External (No Disk Swap)"
                                            },
                                            if spec.supports_full_vanilla_swap {
                                                BadgeTone::Mint
                                            } else {
                                                BadgeTone::Muted
                                            },
                                        );
                                        if spec.interactive_console {
                                            widgets::pill_badge(
                                                ui,
                                                "Detached Console (.cmd)",
                                                BadgeTone::Gold,
                                            );
                                        }
                                    });

                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new("DISCRETE CLI ARGUMENTS")
                                            .font(theme::font_semibold(10.5))
                                            .color(theme::text_muted()),
                                    );
                                    ui.add_space(3.0);
                                    if spec.args.is_empty() {
                                        ui.label(
                                            RichText::new("(No CLI arguments)")
                                                .font(theme::font_mono(11.5))
                                                .color(theme::text_muted()),
                                        );
                                    } else {
                                        ui.horizontal_wrapped(|ui| {
                                            for arg in &spec.args {
                                                Frame::new()
                                                    .fill(theme::bg_surface_2())
                                                    .stroke(Stroke::new(1.0, theme::border_strong()))
                                                    .corner_radius(CornerRadius::same(5))
                                                    .inner_margin(Margin::symmetric(7, 2))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            RichText::new(arg)
                                                                .font(theme::font_mono(11.2))
                                                                .color(theme::text_primary()),
                                                        );
                                                    });
                                            }
                                        });
                                    }

                                    if !spec.env_overrides.is_empty() {
                                        ui.add_space(8.0);
                                        ui.label(
                                            RichText::new("INJECTED ENVIRONMENT OVERRIDES")
                                                .font(theme::font_semibold(10.5))
                                                .color(theme::text_muted()),
                                        );
                                        ui.add_space(3.0);
                                        for (k, v) in &spec.env_overrides {
                                            kv_row(ui, k, v);
                                        }
                                    }
                                });
                            }

                            // 4. Compatibility & Safety Notes
                            if let Some(ref rec) = ins.record {
                                if !rec.compatibility_notes.is_empty() || !rec.warnings.is_empty() {
                                    ui.add_space(8.0);
                                    widgets::surface_card(ui, |ui| {
                                        ui.set_min_width(content_w - 28.0);
                                        ui.set_max_width(content_w - 28.0);
                                        ui.label(
                                            RichText::new("Compatibility & Safety Notes")
                                                .font(theme::font_semibold(13.5))
                                                .color(theme::text_primary()),
                                        );
                                        ui.add_space(5.0);
                                        for w in &rec.warnings {
                                            widgets::callout_banner(
                                                ui,
                                                BadgeTone::Gold,
                                                "Warning",
                                                w,
                                                None,
                                            );
                                            ui.add_space(4.0);
                                        }
                                        for n in &rec.compatibility_notes {
                                            ui.label(
                                                RichText::new(format!("- {n}"))
                                                    .font(theme::font_body(12.0))
                                                    .color(theme::text_secondary()),
                                            );
                                        }
                                    });
                                }
                            }
                        });
                }

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    if let Some(ref rec) = ins.record {
                        if widgets::secondary_button(ui, "Open Folder").clicked() {
                            open_folder_path = Some(rec.root_dir.clone());
                        }
                        if !rec.active {
                            if ui
                                .add_enabled(!running, accent_btn_widget("Set Active", BadgeTone::Pink))
                                .clicked()
                            {
                                activate_id = Some(ins.runner_id.clone());
                            }
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::ghost_button(ui, "Close").clicked() {
                            close_now = true;
                        }
                    });
                });
            });

        if let Some(sha) = copied_sha {
            ctx.copy_text(sha);
            state.push_toast(BadgeTone::Mint, "SHA-256 Copied", "Copied full digest to clipboard.");
        }
        if let Some(path) = open_folder_path {
            self.open_folder(state, &path);
        }
        if let Some(id) = activate_id {
            self.trigger_set_active(state, &id);
            close_now = true;
        }
        if close_now || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.inspect = None;
        }
    }

    fn render_editor_modal(
        &mut self,
        ctx: &egui::Context,
        state: &mut SharedAppState,
        running: bool,
    ) {
        if self.editor.is_none() {
            return;
        }

        let mut close_now = false;
        let mut submit_payload: Option<(&'static str, &'static str, Value)> = None;
        let mut pick_cmd: Option<(&'static str, &'static str, Value)> = None;

        render_modal_backdrop(ctx, "runners_editor_backdrop");

        let title = {
            let ed = self.editor.as_ref().unwrap();
            match ed.mode {
                EditorMode::Add => "Add Custom Runner".to_string(),
                EditorMode::Duplicate => "Duplicate Runner as Custom Entry".to_string(),
                EditorMode::EditCustom => format!("Edit Custom Runner - {}", ed.name),
                EditorMode::Override => format!("Configure Runner Overrides - {}", ed.name),
            }
        };

        Window::new("Runner Editor")
            .id(Id::unique("runners_editor_modal"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .fade_in(false)
            .frame(Frame::window(&ctx.style_of(egui::Theme::Dark)).fill(theme::bg_surface_1()))
            .fixed_size(Vec2::new(730.0, 650.0))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(Order::Foreground)
            .show(ctx, |ui| {
                let ed = self.editor.as_mut().unwrap();
                let override_only = ed.is_override_only();
                let is_add = ed.is_add_like();

                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            RichText::new(&title)
                                .font(theme::font_display(17.0))
                                .color(theme::text_primary()),
                        );
                        ui.label(
                            RichText::new(
                                "Custom profiles save to .launcher/runners.json. External runner folders are never mutated.",
                            )
                            .font(theme::font_body(12.0))
                            .color(theme::text_muted()),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        if widgets::ghost_button(ui, "X").clicked() {
                            close_now = true;
                        }
                    });
                });
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(8.0);

                ScrollArea::vertical()
                    .id_salt("runners_editor_scroll")
                    .max_height(520.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let inner_w = (ui.available_width() - 12.0).max(520.0);
                        ui.set_max_width(inner_w);
                        // Auto-detect bar or override notice
                        if !override_only {
                            Frame::new()
                                .fill(theme::with_alpha(theme::accent_violet(), 34))
                                .stroke(Stroke::new(1.0, theme::border_pink_glow()))
                                .corner_radius(CornerRadius::same(9))
                                .inner_margin(Margin::symmetric(12, 9))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new("Quick Auto-Detect from Disk")
                                                    .font(theme::font_semibold(12.5))
                                                    .color(theme::text_primary()),
                                            );
                                            ui.label(
                                                RichText::new(
                                                    "Pick any Hustler, VODKA, LarpCity, or VIctory folder/executable to auto-fill read-only.",
                                                )
                                                .font(theme::font_body(11.5))
                                                .color(theme::text_secondary()),
                                            );
                                        });
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if widgets::accent_button(
                                                    ui,
                                                    "Pick Exe / Script",
                                                    BadgeTone::Pink,
                                                )
                                                .clicked()
                                                {
                                                    pick_cmd = Some((
                                                        "runners:pick_detect_file",
                                                        "app:pick_file",
                                                        json!({
                                                            "title": "Select Runner Executable or Script",
                                                            "filters": [
                                                                { "name": "Runners & Scripts", "extensions": ["exe", "cmd", "bat", "ps1"] },
                                                                { "name": "All Files", "extensions": ["*"] }
                                                            ]
                                                        }),
                                                    ));
                                                }
                                                if widgets::accent_button(
                                                    ui,
                                                    "Pick Folder",
                                                    BadgeTone::Teal,
                                                )
                                                .clicked()
                                                {
                                                    pick_cmd = Some((
                                                        "runners:pick_detect_folder",
                                                        "app:pick_folder",
                                                        json!({ "title": "Select GTA VI Runner Folder" }),
                                                    ));
                                                }
                                            },
                                        );
                                    });
                                });
                        } else {
                            widgets::callout_banner(
                                ui,
                                BadgeTone::Teal,
                                "Per-Runner Overrides",
                                "Executable and root directory remain managed by discovery. Use Clone on the runner card to create an independent custom entry.",
                                None,
                            );
                        }

                        ui.add_space(10.0);

                        // Row 1: Display Name + Kind
                        let half_w = ((ui.available_width() - 12.0) * 0.5).max(200.0);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            ui.allocate_ui_with_layout(
                                Vec2::new(half_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    field_label(ui, "Display Name");
                                    ui.add_enabled(
                                        !override_only,
                                        TextEdit::singleline(&mut ed.name)
                                            .hint_text("e.g. VODKA v0.9.2 or Hustler Nightly")
                                            .desired_width(half_w),
                                    );
                                },
                            );
                            ui.allocate_ui_with_layout(
                                Vec2::new(half_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    field_label(ui, "Runner Kind");
                                    let prev_kind = ed.kind;
                                    ui.add_enabled_ui(!override_only, |ui| {
                                        egui::ComboBox::from_id_salt("runner_editor_kind_combo")
                                            .width(half_w)
                                            .selected_text(kind_long_label(ed.kind))
                                            .show_ui(ui, |ui| {
                                                for k in [
                                                    RunnerKind::HustlerParity,
                                                    RunnerKind::Vodka,
                                                    RunnerKind::LarpDirect,
                                                    RunnerKind::CustomExe,
                                                    RunnerKind::CustomCmd,
                                                ] {
                                                    ui.selectable_value(
                                                        &mut ed.kind,
                                                        k,
                                                        kind_long_label(k),
                                                    );
                                                }
                                            });
                                    });
                                    if ed.kind != prev_kind && is_add && ed.has_standard_template()
                                    {
                                        let new_k = ed.kind;
                                        ed.apply_arg_template(new_k);
                                    }
                                },
                            );
                        });

                        ui.add_space(8.0);

                        // Row 2: Root Directory
                        field_label(ui, "Runner Root Directory");
                        ui.horizontal(|ui| {
                            let w = if override_only {
                                ui.available_width()
                            } else {
                                (ui.available_width() - 82.0).max(200.0)
                            };
                            ui.add_enabled(
                                !override_only,
                                TextEdit::singleline(&mut ed.root_dir)
                                    .font(theme::font_mono(12.0))
                                    .hint_text("H:\\MyRunner")
                                    .desired_width(w),
                            );
                            if !override_only && widgets::secondary_button(ui, "Browse").clicked() {
                                pick_cmd = Some((
                                    "runners:pick_root",
                                    "app:pick_folder",
                                    json!({
                                        "title": "Select Runner Root Folder",
                                        "directory": if ed.root_dir.is_empty() { Value::Null } else { json!(ed.root_dir) }
                                    }),
                                ));
                            }
                        });

                        ui.add_space(8.0);

                        // Row 3: Executable / Script Path
                        field_label(ui, "Executable or Script Path (.exe / .cmd / .bat / .ps1)");
                        ui.horizontal(|ui| {
                            let w = if override_only {
                                ui.available_width()
                            } else {
                                (ui.available_width() - 82.0).max(200.0)
                            };
                            ui.add_enabled(
                                !override_only,
                                TextEdit::singleline(&mut ed.exe_path)
                                    .font(theme::font_mono(12.0))
                                    .hint_text("H:\\MyRunner\\vodka.exe")
                                    .desired_width(w),
                            );
                            if !override_only && widgets::secondary_button(ui, "Browse").clicked() {
                                pick_cmd = Some((
                                    "runners:pick_exe",
                                    "app:pick_file",
                                    json!({
                                        "title": "Select Runner Binary or Script",
                                        "directory": if ed.root_dir.is_empty() { Value::Null } else { json!(ed.root_dir) },
                                        "filters": [{ "name": "Executables & Scripts", "extensions": ["exe", "cmd", "bat", "ps1"] }]
                                    }),
                                ));
                            }
                        });

                        ui.add_space(8.0);

                        // Row 4: Working Dir + Data Scope
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            ui.allocate_ui_with_layout(
                                Vec2::new(half_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    field_label(ui, "Working Directory");
                                    ui.horizontal(|ui| {
                                        let w = if override_only {
                                            half_w
                                        } else {
                                            (half_w - 78.0).max(120.0)
                                        };
                                        ui.add_enabled(
                                            !override_only,
                                            TextEdit::singleline(&mut ed.working_dir)
                                                .font(theme::font_mono(12.0))
                                                .hint_text("Defaults to Root Directory")
                                                .desired_width(w),
                                        );
                                        if !override_only
                                            && widgets::secondary_button(ui, "Browse").clicked()
                                        {
                                            pick_cmd = Some((
                                                "runners:pick_work",
                                                "app:pick_folder",
                                                json!({ "title": "Select Working Directory" }),
                                            ));
                                        }
                                    });
                                },
                            );
                            ui.allocate_ui_with_layout(
                                Vec2::new(half_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    field_label(ui, "Data & Saves Scope");
                                    widgets::segmented_control(
                                        ui,
                                        &mut ed.data_dir_mode,
                                        &[
                                            (DataDirMode::RunnerLocal, "Runner-Local (Isolated)"),
                                            (DataDirMode::Shared, "Shared (Primary)"),
                                        ],
                                        true,
                                    );
                                },
                            );
                        });

                        // Shared data warning for non-builtin / non-Hustler runners (#35.2)
                        if ed.data_dir_mode == DataDirMode::Shared
                            && (ed.kind != RunnerKind::HustlerParity || !ed.target_is_builtin)
                        {
                            ui.add_space(6.0);
                            widgets::callout_banner(
                                ui,
                                BadgeTone::Gold,
                                "Cross-Runner Data Isolation Warning",
                                "Shared Data passes H:\\GTA6HUST's data/ folder via LARP_DATA_DIR. VODKA and LarpCity write incompatible settings.ini keys and caches - Runner-Local is strongly recommended.",
                                None,
                            );
                        }

                        ui.add_space(8.0);

                        // Row 5: CLI Arguments + Environment Overrides
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            ui.allocate_ui_with_layout(
                                Vec2::new(half_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    field_label(ui, "CLI Arguments (1 per line)");
                                    ui.add(
                                        TextEdit::multiline(&mut ed.args_text)
                                            .font(theme::font_mono(11.5))
                                            .desired_rows(3)
                                            .desired_width(half_w)
                                            .hint_text("-skipToIIS\nPlaceholders: {game_exe} {game_dir} {console}"),
                                    );
                                    ui.horizontal(|ui| {
                                        if widgets::ghost_button(ui, "Hustler (-skipToIIS)")
                                            .clicked()
                                        {
                                            ed.apply_arg_template(RunnerKind::HustlerParity);
                                        }
                                        if widgets::ghost_button(ui, "VODKA / larp run").clicked() {
                                            ed.apply_arg_template(RunnerKind::Vodka);
                                        }
                                    });
                                },
                            );
                            ui.allocate_ui_with_layout(
                                Vec2::new(half_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    field_label(ui, "Environment Overrides (KEY=VALUE)");
                                    ui.add(
                                        TextEdit::multiline(&mut ed.env_text)
                                            .font(theme::font_mono(11.5))
                                            .desired_rows(3)
                                            .desired_width(half_w)
                                            .hint_text("LARP_WEATHER_FIX=1\nLARP_TILE_HEAP_MB=12288"),
                                    );
                                },
                            );
                        });

                        ui.add_space(8.0);

                        // Row 6: Tags + Notes
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            ui.allocate_ui_with_layout(
                                Vec2::new(half_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    field_label(ui, "Tags (comma-separated)");
                                    ui.add(
                                        TextEdit::singleline(&mut ed.tags_text)
                                            .hint_text("vodka, rtx, testing")
                                            .desired_width(half_w),
                                    );
                                },
                            );
                            ui.allocate_ui_with_layout(
                                Vec2::new(half_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    field_label(ui, "Notes");
                                    ui.add(
                                        TextEdit::multiline(&mut ed.notes)
                                            .desired_rows(2)
                                            .desired_width(half_w)
                                            .hint_text("Optional build or compatibility notes..."),
                                    );
                                },
                            );
                        });

                        if is_add {
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                widgets::toggle_switch(ui, &mut ed.set_active, !running);
                                ui.label(
                                    RichText::new("Set as Active Runner immediately after adding")
                                        .font(theme::font_body(12.5))
                                        .color(if running {
                                            theme::text_muted()
                                        } else {
                                            theme::text_primary()
                                        }),
                                );
                            });
                        }

                        if let Some(ref err) = ed.error {
                            ui.add_space(8.0);
                            widgets::callout_banner(
                                ui,
                                BadgeTone::Crimson,
                                "Validation Error",
                                err,
                                None,
                            );
                        }
                    });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let save_lbl = if ed.saving {
                            "Saving..."
                        } else if is_add {
                            "Add Runner"
                        } else {
                            "Save Changes"
                        };
                        if widgets::gradient_cta_button(
                            ui,
                            save_lbl,
                            None,
                            Vec2::new(136.0, 32.0),
                            !ed.saving,
                        )
                        .clicked()
                        {
                            match build_editor_submit(ed) {
                                Ok((tag, cmd, payload)) => {
                                    ed.error = None;
                                    ed.saving = true;
                                    submit_payload = Some((tag, cmd, payload));
                                }
                                Err(msg) => {
                                    ed.error = Some(msg);
                                }
                            }
                        }
                        if widgets::ghost_button(ui, "Cancel").clicked() {
                            close_now = true;
                        }
                    });
                });
            });

        if let Some((tag, cmd, params)) = pick_cmd {
            state.rpc.call(tag, cmd, params);
        }
        if let Some((tag, cmd, payload)) = submit_payload {
            state.rpc.call(tag, cmd, payload);
        }
        if close_now || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.editor = None;
        }
    }

    fn render_remove_confirm_modal(&mut self, ctx: &egui::Context, state: &mut SharedAppState) {
        let Some(rc) = self.remove_confirm.clone() else {
            return;
        };

        let mut close_now = false;
        let mut confirmed = false;

        render_modal_backdrop(ctx, "runners_remove_backdrop");

        Window::new("Confirm Remove Runner")
            .id(Id::unique("runners_remove_modal"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .fade_in(false)
            .frame(Frame::window(&ctx.style_of(egui::Theme::Dark)).fill(theme::bg_surface_1()))
            .fixed_size(Vec2::new(430.0, 165.0))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(Order::Foreground)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!("Remove \"{}\"?", rc.name))
                        .font(theme::font_display(16.0))
                        .color(theme::text_primary()),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "This removes the custom runner entry from .launcher/runners.json. No files inside the runner folder are deleted.",
                    )
                    .font(theme::font_body(12.5))
                    .color(theme::text_secondary()),
                );
                if rc.is_active {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "Because this runner is currently active, the launcher will revert to Hustler - Current Install.",
                        )
                        .font(theme::font_body(12.0))
                        .color(theme::accent_gold()),
                    );
                }
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::danger_button(ui, "Remove Entry").clicked() {
                            confirmed = true;
                        }
                        if widgets::ghost_button(ui, "Cancel").clicked() {
                            close_now = true;
                        }
                    });
                });
            });

        if confirmed {
            state.rpc.call(
                "runners:remove_custom",
                "runners:remove_custom",
                json!({ "id": rc.id }),
            );
            close_now = true;
        }
        if close_now || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.remove_confirm = None;
        }
    }

    fn render_download_modal(
        &mut self,
        ctx: &egui::Context,
        state: &mut SharedAppState,
        running: bool,
    ) {
        if !self.download_modal.open {
            return;
        }

        let mut close_now = false;
        let mut fetch_all = false;
        let mut fetch_single_id: Option<String> = None;
        let mut fetch_custom = false;
        let mut pick_dest = false;
        let mut cancel_dl_id: Option<String> = None;
        let mut set_threads_pref: Option<Option<u32>> = None;
        let mut start_download_payload: Option<Value> = None;

        render_modal_backdrop(ctx, "runners_download_backdrop");

        let screen = ctx.content_rect();
        let modal_w = (screen.width() - 80.0).clamp(680.0, 840.0);
        let modal_h = (screen.height() - 64.0).clamp(540.0, 680.0);

        Window::new("Download GTA VI Runner")
            .id(Id::unique("runners_download_modal"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .fade_in(false)
            .frame(Frame::window(&ctx.style_of(egui::Theme::Dark)).fill(theme::bg_surface_1()))
            .fixed_size(Vec2::new(modal_w, modal_h))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(Order::Foreground)
            .show(ctx, |ui| {
                let dm = &mut self.download_modal;
                let inner_w = (modal_w - 28.0).max(600.0);
                let busy_download = dm.active_download_id.is_some();

                // Header
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            RichText::new("Download & Install GTA VI Runner")
                                .font(theme::font_display(18.0))
                                .color(theme::text_primary()),
                        );
                        ui.label(
                            RichText::new(
                                "Hardened HTTPS-only WinHTTP engine (TLS 1.2/1.3, SSRF guard, SHA-256 verify, Runner-Local isolation).",
                            )
                            .font(theme::font_body(12.0))
                            .color(theme::text_secondary()),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        if widgets::ghost_button(ui, "Close").clicked() {
                            close_now = true;
                        }
                    });
                });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(8.0);

                // System Hardware Concurrency + Install Destination Strip
                Frame::new()
                    .fill(theme::bg_surface_2())
                    .stroke(Stroke::new(1.0, theme::border_subtle()))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 9))
                    .show(ui, |ui| {
                        ui.set_min_width(inner_w - 24.0);
                        ui.spacing_mut().item_spacing.y = 7.0;

                        // Row 1: System Auto Thread Sizing
                        let prof = &dm.system_profile;
                        let avail_gb = (prof.avail_ram_mb as f64) / 1024.0;
                        let auto_lbl = format!(
                            "Auto ({} threads · {} CPUs · {:.1} GB RAM avail)",
                            prof.recommended_range_threads, prof.logical_cpus, avail_gb
                        );

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Download Concurrency")
                                    .font(theme::font_semibold(12.0))
                                    .color(theme::text_primary()),
                            );
                            widgets::pill_badge(ui, &auto_lbl, BadgeTone::Teal);

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let cur_label = match dm.threads_override {
                                    None => format!(
                                        "Auto ({} threads)",
                                        prof.recommended_range_threads
                                    ),
                                    Some(n) => format!("{n} thread{}", if n == 1 { "" } else { "s" }),
                                };
                                ComboBox::from_id_salt("runner_dl_threads_combo")
                                    .width(152.0)
                                    .selected_text(cur_label)
                                    .show_ui(ui, |ui| {
                                        let is_auto = dm.threads_override.is_none();
                                        if ui
                                            .selectable_label(
                                                is_auto,
                                                format!(
                                                    "Auto ({} threads)",
                                                    prof.recommended_range_threads
                                                ),
                                            )
                                            .clicked()
                                            && !is_auto
                                        {
                                            set_threads_pref = Some(None);
                                        }
                                        for n in [1u32, 2, 4, 6, 8] {
                                            let selected = dm.threads_override == Some(n);
                                            let lbl = format!(
                                                "{n} thread{}",
                                                if n == 1 { "" } else { "s" }
                                            );
                                            if ui.selectable_label(selected, lbl).clicked()
                                                && !selected
                                            {
                                                set_threads_pref = Some(Some(n));
                                            }
                                        }
                                    });
                                ui.label(
                                    RichText::new("Worker Pool:")
                                        .font(theme::font_body(11.5))
                                        .color(theme::text_muted()),
                                );
                            });
                        });

                        // Row 2: Install Location Picker
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Install Folder:")
                                    .font(theme::font_semibold(11.8))
                                    .color(theme::text_muted()),
                            );
                            let dest_display = if dm.custom_install_dir.trim().is_empty() {
                                format!("{}\\<slug>", dm.default_install_root)
                            } else {
                                dm.custom_install_dir.clone()
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(truncate_middle_or_end(&dest_display, 46))
                                        .font(theme::font_mono(11.2))
                                        .color(theme::text_primary()),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&dest_display);

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add_enabled(!busy_download, secondary_btn_widget("Choose Folder..."))
                                    .clicked()
                                {
                                    pick_dest = true;
                                }
                                if !dm.custom_install_dir.trim().is_empty()
                                    && widgets::ghost_button(ui, "Use Default").clicked()
                                {
                                    dm.custom_install_dir.clear();
                                }
                                ui.checkbox(
                                    &mut dm.set_active_after_install,
                                    RichText::new("Set Active")
                                        .font(theme::font_body(11.5))
                                        .color(theme::text_secondary()),
                                );
                            });
                        });
                    });

                ui.add_space(8.0);

                // Live Streaming Download Progress Panel (75ms push events)
                if let Some(ref prog) = dm.active_progress {
                    let tone = if prog.done {
                        if prog.ok {
                            BadgeTone::Mint
                        } else if prog.cancelled {
                            BadgeTone::Gold
                        } else {
                            BadgeTone::Crimson
                        }
                    } else {
                        BadgeTone::Teal
                    };
                    Frame::new()
                        .fill(theme::bg_surface_2())
                        .stroke(Stroke::new(1.1, tone.border()))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_min_width(inner_w - 24.0);
                            ui.horizontal(|ui| {
                                let stage_lbl = match prog.stage.as_str() {
                                    "probing" => "Probing HTTPS",
                                    "downloading" => "Downloading",
                                    "verifying" => "Verifying SHA-256",
                                    "extracting" => "Extracting Safely",
                                    "registering" => "Registering",
                                    "done" => "Installed",
                                    "cancelled" => "Cancelled",
                                    _ => "Error",
                                };
                                widgets::pill_badge(ui, stage_lbl, tone);
                                ui.label(
                                    RichText::new(&prog.label)
                                        .font(theme::font_semibold(12.2))
                                        .color(theme::text_primary()),
                                );
                                if prog.active_threads > 0 && !prog.done {
                                    widgets::pill_badge(
                                        ui,
                                        &format!(
                                            "{} thread{}",
                                            prog.active_threads,
                                            if prog.active_threads == 1 { "" } else { "s" }
                                        ),
                                        BadgeTone::Violet,
                                    );
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if !prog.done {
                                        if widgets::danger_button(ui, "Cancel").clicked() {
                                            cancel_dl_id = Some(prog.download_id.clone());
                                        }
                                    }
                                    let speed_str = if prog.speed_bps > 0 && !prog.done {
                                        format!(" · {}/s", format_bytes(prog.speed_bps))
                                    } else {
                                        String::new()
                                    };
                                    let bytes_str = if prog.total_bytes > 0 {
                                        format!(
                                            "{} / {}{speed_str}",
                                            format_bytes(prog.bytes_downloaded),
                                            format_bytes(prog.total_bytes)
                                        )
                                    } else if prog.bytes_downloaded > 0 {
                                        format!("{}{speed_str}", format_bytes(prog.bytes_downloaded))
                                    } else {
                                        format!("{:.0}%", prog.percent)
                                    };
                                    ui.label(
                                        RichText::new(bytes_str)
                                            .font(theme::font_mono(11.0))
                                            .color(theme::text_secondary()),
                                    );
                                });
                            });
                            ui.add_space(5.0);
                            let frac = (prog.percent / 100.0).clamp(0.0, 1.0);
                            let (bar_rect, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 6.0),
                                Sense::hover(),
                            );
                            ui.painter().rect_filled(
                                bar_rect,
                                CornerRadius::same(3),
                                theme::bg_surface_3(),
                            );
                            let fill_w = (bar_rect.width() * frac).max(if frac > 0.0 { 4.0 } else { 0.0 });
                            ui.painter().rect_filled(
                                Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, bar_rect.height())),
                                CornerRadius::same(3),
                                tone.accent(),
                            );
                            if let Some(ref err) = prog.error {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(err)
                                        .font(theme::font_body(11.5))
                                        .color(theme::accent_crimson()),
                                );
                            }
                        });
                    ui.add_space(8.0);
                } else if let Some(ref err) = dm.last_error {
                    widgets::callout_banner(ui, BadgeTone::Crimson, "Notice", err, None);
                    ui.add_space(8.0);
                }

                // Segmented Tab Switcher + Fetch All CTA
                ui.horizontal(|ui| {
                    widgets::segmented_control(
                        ui,
                        &mut dm.tab,
                        &[
                            (
                                DownloadModalTab::Catalog,
                                &format!("Verified Catalog ({})", dm.catalog.len()),
                            ),
                            (DownloadModalTab::Custom, "Custom Repo / Direct HTTPS URL"),
                        ],
                        true,
                    );

                    if dm.tab == DownloadModalTab::Catalog {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let lbl = if dm.fetching_releases {
                                "Fetching Releases..."
                            } else {
                                "Fetch All Releases"
                            };
                            if ui
                                .add_enabled(
                                    !dm.fetching_releases && !busy_download,
                                    accent_btn_widget(lbl, BadgeTone::Pink),
                                )
                                .clicked()
                            {
                                fetch_all = true;
                            }
                        });
                    }
                });

                ui.add_space(8.0);

                let scroll_h = (modal_h - if dm.active_progress.is_some() { 315.0 } else { 240.0 })
                    .max(200.0);

                ScrollArea::vertical()
                    .id_salt("runners_download_scroll")
                    .max_height(scroll_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let content_w = (ui.available_width() - 10.0).max(560.0);
                        ui.set_max_width(content_w);

                        match dm.tab {
                            DownloadModalTab::Catalog => {
                                if dm.loading_catalog && dm.catalog.is_empty() {
                                    widgets::loading_spinner_row(
                                        ui,
                                        "Loading verified open-source runner catalog...",
                                    );
                                    return;
                                }

                                let catalog_snap = dm.catalog.clone();
                                for entry in &catalog_snap {
                                    let rel = dm.releases.get(&entry.id).cloned();
                                    let sel_idx = dm
                                        .selected_asset_idx
                                        .entry(entry.id.clone())
                                        .or_insert(0);

                                    let border = if rel.as_ref().is_some_and(|r| r.ok) {
                                        theme::with_alpha(theme::accent_teal(), 130)
                                    } else {
                                        theme::border_subtle()
                                    };

                                    Frame::new()
                                        .fill(theme::bg_surface_2())
                                        .stroke(Stroke::new(1.0, border))
                                        .corner_radius(CornerRadius::same(8))
                                        .inner_margin(Margin::symmetric(12, 10))
                                        .show(ui, |ui| {
                                            ui.set_min_width(content_w - 24.0);
                                            ui.horizontal(|ui| {
                                                ui.vertical(|ui| {
                                                    ui.spacing_mut().item_spacing.y = 3.0;
                                                    ui.horizontal_wrapped(|ui| {
                                                        ui.label(
                                                            RichText::new(&entry.name)
                                                                .font(theme::font_semibold(14.0))
                                                                .color(theme::text_primary()),
                                                        );
                                                        if let Some(sc) = entry.portwatch_score {
                                                            widgets::pill_badge(
                                                                ui,
                                                                &format!("PortWatch {sc:.1}%"),
                                                                if sc >= 85.0 {
                                                                    BadgeTone::Mint
                                                                } else {
                                                                    BadgeTone::Gold
                                                                },
                                                            );
                                                        }
                                                        if entry.dev_verified {
                                                            widgets::pill_badge(
                                                                ui,
                                                                "Dev Verified",
                                                                BadgeTone::Teal,
                                                            );
                                                        }
                                                        if entry.installed_locally {
                                                            widgets::pill_badge(
                                                                ui,
                                                                "Installed",
                                                                BadgeTone::Violet,
                                                            );
                                                        }
                                                    });
                                                    ui.label(
                                                        RichText::new(&entry.source_label)
                                                            .font(theme::font_mono(11.0))
                                                            .color(theme::text_muted()),
                                                    );
                                                    ui.label(
                                                        RichText::new(&entry.description)
                                                            .font(theme::font_body(11.8))
                                                            .color(theme::text_secondary()),
                                                    );
                                                });

                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Min),
                                                    |ui| {
                                                        let fetching_this = dm.fetching_releases
                                                            && dm
                                                                .fetching_target
                                                                .as_deref()
                                                                .is_none_or(|t| t == entry.id);
                                                        let chk_lbl = if fetching_this {
                                                            "Checking..."
                                                        } else if rel.is_some() {
                                                            "Refresh"
                                                        } else {
                                                            "Check Release"
                                                        };
                                                        if ui
                                                            .add_enabled(
                                                                !dm.fetching_releases && !busy_download,
                                                                secondary_btn_widget(chk_lbl),
                                                            )
                                                            .clicked()
                                                        {
                                                            fetch_single_id = Some(entry.id.clone());
                                                        }
                                                    },
                                                );
                                            });

                                            if let Some(ref r) = rel {
                                                ui.add_space(6.0);
                                                ui.separator();
                                                ui.add_space(6.0);
                                                if !r.ok {
                                                    ui.label(
                                                        RichText::new(
                                                            r.error
                                                                .as_deref()
                                                                .unwrap_or("Release lookup failed"),
                                                        )
                                                        .font(theme::font_body(11.5))
                                                        .color(theme::accent_crimson()),
                                                    );
                                                } else if r.assets.is_empty() {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "Release {} found, but no Windows portable .zip/.7z asset is attached.",
                                                            r.version.as_deref().unwrap_or("latest")
                                                        ))
                                                        .font(theme::font_body(11.5))
                                                        .color(theme::accent_gold()),
                                                    );
                                                } else {
                                                    if *sel_idx >= r.assets.len() {
                                                        *sel_idx = 0;
                                                    }
                                                    let chosen = &r.assets[*sel_idx];
                                                    ui.horizontal(|ui| {
                                                        if let Some(ref ver) = r.version {
                                                            widgets::pill_badge(
                                                                ui,
                                                                ver,
                                                                BadgeTone::Pink,
                                                            );
                                                        }
                                                        if r.assets.len() > 1 {
                                                            ComboBox::from_id_salt(format!(
                                                                "asset_pick_{}",
                                                                entry.id
                                                            ))
                                                            .width(235.0)
                                                            .selected_text(&chosen.name)
                                                            .show_ui(ui, |ui| {
                                                                for (ai, a) in
                                                                    r.assets.iter().enumerate()
                                                                {
                                                                    let lbl = if a.size_bytes > 0 {
                                                                        format!(
                                                                            "{} ({})",
                                                                            a.name,
                                                                            format_bytes(
                                                                                a.size_bytes
                                                                            )
                                                                        )
                                                                    } else {
                                                                        a.name.clone()
                                                                    };
                                                                    ui.selectable_value(
                                                                        sel_idx, ai, lbl,
                                                                    );
                                                                }
                                                            });
                                                        } else {
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{}{}",
                                                                    chosen.name,
                                                                    if chosen.size_bytes > 0 {
                                                                        format!(
                                                                            " ({})",
                                                                            format_bytes(
                                                                                chosen.size_bytes
                                                                            )
                                                                        )
                                                                    } else {
                                                                        String::new()
                                                                    }
                                                                ))
                                                                .font(theme::font_mono(11.2))
                                                                .color(theme::text_primary()),
                                                            );
                                                        }

                                                        if chosen.sha256.is_some() {
                                                            widgets::pill_badge(
                                                                ui,
                                                                "SHA-256 Verified",
                                                                BadgeTone::Mint,
                                                            );
                                                        } else {
                                                            widgets::pill_badge(
                                                                ui,
                                                                "No SHA Sidecar",
                                                                BadgeTone::Muted,
                                                            );
                                                        }

                                                        ui.with_layout(
                                                            Layout::right_to_left(Align::Center),
                                                            |ui| {
                                                                if widgets::gradient_cta_button(
                                                                    ui,
                                                                    "Download & Install",
                                                                    None,
                                                                    Vec2::new(146.0, 28.0),
                                                                    !busy_download && !running,
                                                                )
                                                                .clicked()
                                                                {
                                                                    let install_dir_val = if dm
                                                                        .custom_install_dir
                                                                        .trim()
                                                                        .is_empty()
                                                                    {
                                                                        Value::Null
                                                                    } else {
                                                                        json!(
                                                                            PathBuf::from(
                                                                                dm.custom_install_dir
                                                                                    .trim()
                                                                            )
                                                                            .join(&entry.slug)
                                                                            .display()
                                                                            .to_string()
                                                                        )
                                                                    };
                                                                    start_download_payload = Some(
                                                                        json!({
                                                                            "catalog_id": entry.id,
                                                                            "slug": entry.slug,
                                                                            "name": entry.name,
                                                                            "version": r.version,
                                                                            "asset_url": chosen.download_url,
                                                                            "asset_name": chosen.name,
                                                                            "expected_sha256": chosen.sha256,
                                                                            "install_dir": install_dir_val,
                                                                            "set_active": dm.set_active_after_install,
                                                                            "max_threads": dm.threads_override,
                                                                        }),
                                                                    );
                                                                }
                                                            },
                                                        );
                                                    });
                                                }
                                            }
                                        });
                                    ui.add_space(7.0);
                                }
                            }
                            DownloadModalTab::Custom => {
                                Frame::new()
                                    .fill(theme::bg_surface_2())
                                    .stroke(Stroke::new(1.0, theme::border_subtle()))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(14))
                                    .show(ui, |ui| {
                                        ui.set_min_width(content_w - 28.0);
                                        ui.spacing_mut().item_spacing.y = 8.0;

                                        field_label(
                                            ui,
                                            "GitHub owner/repo, Forgejo/Codefloe Repo URL, or Direct HTTPS Archive (.zip / .7z)",
                                        );
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                TextEdit::singleline(&mut dm.custom_source_input)
                                                    .hint_text(
                                                        "e.g. recompdev/tequila  or  https://git.gtahub.st/whwin/vodka  or  https://.../runner.zip",
                                                    )
                                                    .desired_width(content_w - 175.0),
                                            );
                                            if ui
                                                .add_enabled(
                                                    !dm.fetching_releases
                                                        && !busy_download
                                                        && !dm.custom_source_input.trim().is_empty(),
                                                    accent_btn_widget(
                                                        if dm.fetching_releases {
                                                            "Resolving..."
                                                        } else {
                                                            "Resolve Release"
                                                        },
                                                        BadgeTone::Teal,
                                                    ),
                                                )
                                                .clicked()
                                            {
                                                fetch_custom = true;
                                            }
                                        });

                                        ui.checkbox(
                                            &mut dm.custom_include_prereleases,
                                            RichText::new("Include pre-releases when checking repository")
                                                .font(theme::font_body(12.0))
                                                .color(theme::text_secondary()),
                                        );

                                        ui.horizontal(|ui| {
                                            ui.vertical(|ui| {
                                                field_label(ui, "Optional Runner Display Name");
                                                ui.add(
                                                    TextEdit::singleline(&mut dm.custom_display_name)
                                                        .hint_text("Auto-detected from release/folder")
                                                        .desired_width((content_w - 50.0) * 0.45),
                                                );
                                            });
                                            ui.add_space(10.0);
                                            ui.vertical(|ui| {
                                                field_label(ui, "Optional Expected SHA-256 (64 hex)");
                                                ui.add(
                                                    TextEdit::singleline(
                                                        &mut dm.custom_expected_sha256,
                                                    )
                                                    .hint_text("Auto-filled if SHA256SUMS.txt present")
                                                    .desired_width((content_w - 50.0) * 0.50),
                                                );
                                            });
                                        });

                                        if let Some(ref rel) = dm.custom_release {
                                            ui.add_space(6.0);
                                            ui.separator();
                                            ui.add_space(6.0);
                                            if !rel.ok {
                                                ui.label(
                                                    RichText::new(
                                                        rel.error
                                                            .as_deref()
                                                            .unwrap_or("Failed to resolve custom source"),
                                                    )
                                                    .font(theme::font_body(12.0))
                                                    .color(theme::accent_crimson()),
                                                );
                                            } else if !rel.assets.is_empty() {
                                                if dm.custom_selected_asset >= rel.assets.len() {
                                                    dm.custom_selected_asset = 0;
                                                }
                                                let chosen = &rel.assets[dm.custom_selected_asset];
                                                ui.horizontal(|ui| {
                                                    widgets::pill_badge(
                                                        ui,
                                                        rel.version
                                                            .as_deref()
                                                            .unwrap_or("Resolved"),
                                                        BadgeTone::Mint,
                                                    );
                                                    ComboBox::from_id_salt("custom_asset_combo")
                                                        .width(280.0)
                                                        .selected_text(&chosen.name)
                                                        .show_ui(ui, |ui| {
                                                            for (ai, a) in
                                                                rel.assets.iter().enumerate()
                                                            {
                                                                ui.selectable_value(
                                                                    &mut dm.custom_selected_asset,
                                                                    ai,
                                                                    &a.name,
                                                                );
                                                            }
                                                        });
                                                    if chosen.sha256.is_some()
                                                        || !dm.custom_expected_sha256.trim().is_empty()
                                                    {
                                                        widgets::pill_badge(
                                                            ui,
                                                            "SHA-256 Ready",
                                                            BadgeTone::Mint,
                                                        );
                                                    }
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            if widgets::gradient_cta_button(
                                                                ui,
                                                                "Download & Install",
                                                                None,
                                                                Vec2::new(150.0, 28.0),
                                                                !busy_download && !running,
                                                            )
                                                            .clicked()
                                                            {
                                                                let sha_val = if !dm
                                                                    .custom_expected_sha256
                                                                    .trim()
                                                                    .is_empty()
                                                                {
                                                                    Some(
                                                                        dm.custom_expected_sha256
                                                                            .trim()
                                                                            .to_string(),
                                                                    )
                                                                } else {
                                                                    chosen.sha256.clone()
                                                                };
                                                                let name_val = if dm
                                                                    .custom_display_name
                                                                    .trim()
                                                                    .is_empty()
                                                                {
                                                                    None
                                                                } else {
                                                                    Some(
                                                                        dm.custom_display_name
                                                                            .trim()
                                                                            .to_string(),
                                                                    )
                                                                };
                                                                let install_dir_val = if dm
                                                                    .custom_install_dir
                                                                    .trim()
                                                                    .is_empty()
                                                                {
                                                                    Value::Null
                                                                } else {
                                                                    json!(dm.custom_install_dir.trim())
                                                                };
                                                                start_download_payload = Some(
                                                                    json!({
                                                                        "catalog_id": "custom",
                                                                        "name": name_val,
                                                                        "version": rel.version,
                                                                        "asset_url": chosen.download_url,
                                                                        "asset_name": chosen.name,
                                                                        "expected_sha256": sha_val,
                                                                        "install_dir": install_dir_val,
                                                                        "set_active": dm.set_active_after_install,
                                                                        "max_threads": dm.threads_override,
                                                                    }),
                                                                );
                                                            }
                                                        },
                                                    );
                                                });
                                            }
                                        }
                                    });
                            }
                        }
                    });
            });

        if let Some(override_val) = set_threads_pref {
            self.download_modal.threads_override = override_val;
            state.rpc.call(
                "runners:set_download_threads",
                "runners:set_download_threads",
                json!({ "threads": override_val }),
            );
        }
        if pick_dest {
            state.rpc.call(
                "runners:pick_download_dir",
                "app:pick_folder",
                json!({ "title": "Choose Destination Folder for Downloaded Runner (Never <game> or bin\\)" }),
            );
        }
        if fetch_all {
            self.download_modal.fetching_releases = true;
            self.download_modal.fetching_target = None;
            state.rpc.call(
                "runners:fetch_releases",
                "runners:fetch_releases",
                json!({ "max_threads": self.download_modal.threads_override }),
            );
        }
        if let Some(cid) = fetch_single_id {
            self.download_modal.fetching_releases = true;
            self.download_modal.fetching_target = Some(cid.clone());
            state.rpc.call(
                "runners:fetch_releases",
                "runners:fetch_releases",
                json!({
                    "catalog_id": cid,
                    "max_threads": self.download_modal.threads_override,
                }),
            );
        }
        if fetch_custom {
            self.download_modal.fetching_releases = true;
            self.download_modal.fetching_target = Some("custom".to_string());
            state.rpc.call(
                "runners:fetch_custom_release",
                "runners:fetch_releases",
                json!({
                    "custom_url": self.download_modal.custom_source_input.trim(),
                    "include_prereleases": self.download_modal.custom_include_prereleases,
                }),
            );
        }
        if let Some(dl_id) = cancel_dl_id {
            state.rpc.call(
                "runners:cancel_download",
                "runners:cancel_download",
                json!({ "download_id": dl_id }),
            );
        }
        if let Some(payload) = start_download_payload {
            self.download_modal.last_error = None;
            state.rpc.call(
                "runners:download_runner",
                "runners:download_runner",
                payload,
            );
        }
        if close_now || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.download_modal.open = false;
        }
    }
}

// === Helper Widgets & Formatters ===

fn render_modal_backdrop(ctx: &egui::Context, id_str: &str) {
    let screen = ctx.content_rect();
    Area::new(Id::unique(id_str))
        .fixed_pos(screen.min)
        .order(Order::Middle)
        .fade_in(false)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(
                rect,
                CornerRadius::ZERO,
                Color32::from_black_alpha(crate::native_ui::accessibility::modal_scrim_alpha()),
            );
        });
}

fn paint_top_sunset_bar(painter: &egui::Painter, card_rect: Rect) {
    let left = card_rect.left() + 12.0;
    let right = card_rect.right() - 12.0;
    let y0 = card_rect.top() + 1.0;
    let y1 = y0 + 3.0;
    let total = (right - left).max(1.0);
    let stops = [
        (0.0_f32, theme::accent_violet()),
        (0.36, theme::accent_pink()),
        (0.68, theme::accent_coral()),
        (1.0, theme::accent_gold()),
    ];
    for w in stops.windows(2) {
        let x0 = left + total * w[0].0;
        let x1 = left + total * w[1].0;
        let seg = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
        let mid_c = Color32::from_rgb(
            ((w[0].1.r() as u16 + w[1].1.r() as u16) / 2) as u8,
            ((w[0].1.g() as u16 + w[1].1.g() as u16) / 2) as u8,
            ((w[0].1.b() as u16 + w[1].1.b() as u16) / 2) as u8,
        );
        painter.rect_filled(seg, CornerRadius::same(1), mid_c);
    }
}

fn meta_cell(ui: &mut Ui, width: f32, label: &str, value: &str) {
    ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(Align::Min), |ui| {
        ui.set_min_width(width);
        ui.set_max_width(width);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(
            RichText::new(label)
                .font(theme::font_semibold(10.0))
                .color(theme::text_muted()),
        );
        let max_chars = (width / 7.2).max(14.0) as usize;
        let short = truncate_middle_or_end(value, max_chars);
        ui.add(
            egui::Label::new(
                RichText::new(short)
                    .font(theme::font_mono(11.3))
                    .color(theme::text_primary()),
            )
            .truncate(),
        )
        .on_hover_text(value);
    });
}

fn field_label(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::font_semibold(11.8))
            .color(theme::text_primary()),
    );
}

fn kv_row(ui: &mut Ui, key: &str, val: &str) {
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(Vec2::new(112.0, 0.0), Layout::left_to_right(Align::Min), |ui| {
            ui.label(
                RichText::new(key)
                    .font(theme::font_semibold(11.5))
                    .color(theme::text_muted()),
            );
        });
        ui.label(
            RichText::new(val)
                .font(theme::font_mono(11.5))
                .color(theme::text_primary()),
        );
    });
}

fn render_sha_box(ui: &mut Ui, sha: &str) -> bool {
    let mut copied = false;
    Frame::new()
        .fill(theme::bg_input())
        .stroke(Stroke::new(1.0, theme::border_subtle()))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("SHA-256: {sha}"))
                        .font(theme::font_mono(10.5))
                        .color(theme::accent_teal()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::ghost_button(ui, "Copy").clicked() {
                        copied = true;
                    }
                });
            });
        });
    copied
}

/// Exact galley-measured pill row packer so pills NEVER clip horizontally or wrap vertically.
fn render_pill_rows(ui: &mut Ui, pills: &[(&str, BadgeTone)], max_w: f32) {
    let font = theme::font_semibold(11.0);
    let gap = 6.0_f32;
    let pad = 18.0_f32;
    let mut rows: Vec<Vec<(&str, BadgeTone)>> = vec![Vec::new()];
    let mut row_w = 0.0_f32;

    for &(text, tone) in pills {
        let tw = ui
            .painter()
            .layout_no_wrap(text.to_string(), font.clone(), tone.accent())
            .size()
            .x;
        let w = tw + pad;
        let needed = if row_w > 0.0 { gap + w } else { w };
        if row_w > 0.0 && row_w + needed > max_w {
            rows.push(vec![(text, tone)]);
            row_w = w;
        } else {
            rows.last_mut().unwrap().push((text, tone));
            row_w += needed;
        }
    }

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for row in rows {
            if row.is_empty() {
                continue;
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (text, tone) in row {
                    widgets::pill_badge(ui, text, tone);
                }
            });
        }
    });
}

fn render_tag_chips(ui: &mut Ui, tags: &[String], max_w: f32) {
    let font = theme::font_body(10.5);
    let gap = 5.0_f32;
    let pad = 16.0_f32;
    let mut rows: Vec<Vec<String>> = vec![Vec::new()];
    let mut row_w = 0.0_f32;

    for t in tags {
        let lbl = format!("#{t}");
        let tw = ui
            .painter()
            .layout_no_wrap(lbl.clone(), font.clone(), theme::text_muted())
            .size()
            .x;
        let w = tw + pad;
        let needed = if row_w > 0.0 { gap + w } else { w };
        if row_w > 0.0 && row_w + needed > max_w {
            rows.push(vec![lbl]);
            row_w = w;
        } else {
            rows.last_mut().unwrap().push(lbl);
            row_w += needed;
        }
    }

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for row in rows {
            if row.is_empty() {
                continue;
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for lbl in row {
                    Frame::new()
                        .fill(theme::with_alpha(theme::bg_surface_3(), 140))
                        .stroke(Stroke::new(1.0, theme::border_subtle()))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(7, 1))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(lbl)
                                        .font(theme::font_body(10.5))
                                        .color(theme::text_muted()),
                                )
                                .extend(),
                            );
                        });
                }
            });
        }
    });
}

fn render_capability_chips(ui: &mut Ui, caps: &RunnerCapabilities, max_w: f32) {
    let mut items: Vec<(String, BadgeTone)> = Vec::new();
    if caps.has_d3d12 {
        items.push(("D3D12".to_string(), BadgeTone::Teal));
    }
    if caps.has_dlss {
        items.push(("DLSS".to_string(), BadgeTone::Teal));
    }
    if caps.has_dlssd {
        items.push(("Ray Recon".to_string(), BadgeTone::Pink));
    }
    if caps.has_streamline {
        items.push(("Streamline FG".to_string(), BadgeTone::Teal));
    }
    if caps.has_dlssnr {
        items.push(("DLSS 5 NR".to_string(), BadgeTone::Pink));
    }
    if caps.has_fsr {
        items.push(("FSR".to_string(), BadgeTone::Gold));
    }
    if caps.has_xess {
        items.push(("XeSS".to_string(), BadgeTone::Violet));
    }
    if caps.has_mfg_unlocker {
        items.push(("MFG Unlocker".to_string(), BadgeTone::Gold));
    }
    if caps.has_vise {
        let lbl = match caps.vise_version.as_deref() {
            Some(v) => format!("VISE {v}"),
            None => "VISE".to_string(),
        };
        items.push((lbl, BadgeTone::Violet));
    }
    if caps.has_vicehook {
        items.push(("ViceHook".to_string(), BadgeTone::Violet));
    }
    if caps.has_truekeys {
        items.push(("TrueKeys".to_string(), BadgeTone::Mint));
    }
    if caps.has_render_pack {
        items.push(("render.pack".to_string(), BadgeTone::Mint));
    }
    if caps.has_shader_replace {
        items.push(("shader-replace".to_string(), BadgeTone::Neutral));
    }
    if caps.mods_count > 0 {
        items.push((
            format!(
                "{} Native Mod{}",
                caps.mods_count,
                if caps.mods_count == 1 { "" } else { "s" }
            ),
            BadgeTone::Neutral,
        ));
    }
    if caps.plugins_count > 0 {
        items.push((
            format!(
                "{} Plugin{}",
                caps.plugins_count,
                if caps.plugins_count == 1 { "" } else { "s" }
            ),
            BadgeTone::Neutral,
        ));
    }
    if caps.scripts_count > 0 {
        items.push((
            format!(
                "{} Script{}",
                caps.scripts_count,
                if caps.scripts_count == 1 { "" } else { "s" }
            ),
            BadgeTone::Neutral,
        ));
    }
    if caps.has_local_saves {
        items.push(("Local Saves".to_string(), BadgeTone::Mint));
    }

    if items.is_empty() {
        return;
    }

    let font = theme::font_mono(10.5);
    let gap = 5.0_f32;
    let pad = 14.0_f32;
    let mut rows: Vec<Vec<(String, BadgeTone)>> = vec![Vec::new()];
    let mut row_w = 0.0_f32;

    for (lbl, tone) in items {
        let tw = ui
            .painter()
            .layout_no_wrap(lbl.clone(), font.clone(), tone.accent())
            .size()
            .x;
        let w = tw + pad;
        let needed = if row_w > 0.0 { gap + w } else { w };
        if row_w > 0.0 && row_w + needed > max_w {
            rows.push(vec![(lbl, tone)]);
            row_w = w;
        } else {
            rows.last_mut().unwrap().push((lbl, tone));
            row_w += needed;
        }
    }

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for row in rows {
            if row.is_empty() {
                continue;
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (lbl, tone) in row {
                    Frame::new()
                        .fill(tone.fill())
                        .stroke(Stroke::new(1.0, tone.border()))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(6, 1))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(lbl)
                                        .font(theme::font_mono(10.5))
                                        .color(tone.accent()),
                                )
                                .extend(),
                            );
                        });
                }
            });
        }
    });
}

fn secondary_btn_widget(label: &str) -> egui::Button<'_> {
    egui::Button::new(
        RichText::new(label)
            .font(theme::font_semibold(12.5))
            .color(theme::text_primary()),
    )
    .fill(theme::bg_surface_2())
    .stroke(Stroke::new(1.0, theme::border_strong()))
    .corner_radius(CornerRadius::same(8))
}

fn accent_btn_widget(label: &str, tone: BadgeTone) -> egui::Button<'_> {
    egui::Button::new(
        RichText::new(label)
            .font(theme::font_semibold(12.5))
            .color(tone.accent()),
    )
    .fill(tone.fill())
    .stroke(Stroke::new(1.0, tone.border()))
    .corner_radius(CornerRadius::same(8))
}

fn ghost_btn_widget(label: &str) -> egui::Button<'_> {
    egui::Button::new(
        RichText::new(label)
            .font(theme::font_body(12.2))
            .color(theme::text_secondary()),
    )
    .fill(Color32::TRANSPARENT)
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(6))
}

fn build_editor_submit(ed: &RunnerEditorState) -> Result<(&'static str, &'static str, Value), String> {
    let env_map = parse_env_textarea(&ed.env_text)?;
    let args: Vec<String> = ed
        .args_text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    let tags: Vec<String> = ed
        .tags_text
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    let notes = {
        let t = ed.notes.trim();
        if t.is_empty() {
            Value::Null
        } else {
            json!(t)
        }
    };

    if ed.is_override_only() {
        let id = ed
            .target_id
            .as_deref()
            .ok_or_else(|| "Missing target runner ID.".to_string())?;
        return Ok((
            "runners:update_custom",
            "runners:update_custom",
            json!({
                "id": id,
                "args": args,
                "env_overrides": env_map,
                "data_dir_mode": ed.data_dir_mode,
                "notes": notes,
                "tags": tags,
            }),
        ));
    }

    if ed.name.trim().is_empty() {
        return Err("Please enter a runner display name.".to_string());
    }
    if ed.exe_path.trim().is_empty() {
        return Err("Please select an executable or script path.".to_string());
    }

    let root_val = if ed.root_dir.trim().is_empty() {
        Value::Null
    } else {
        json!(ed.root_dir.trim())
    };
    let work_val = if ed.working_dir.trim().is_empty() {
        root_val.clone()
    } else {
        json!(ed.working_dir.trim())
    };

    if ed.is_add_like() {
        Ok((
            "runners:add_custom",
            "runners:add_custom",
            json!({
                "name": ed.name.trim(),
                "kind": ed.kind,
                "root_dir": root_val,
                "exe_path": ed.exe_path.trim(),
                "working_dir": work_val,
                "args": args,
                "env_overrides": env_map,
                "data_dir_mode": ed.data_dir_mode,
                "notes": notes,
                "tags": tags,
                "set_active": ed.set_active,
            }),
        ))
    } else {
        let id = ed
            .target_id
            .as_deref()
            .ok_or_else(|| "Missing custom runner ID.".to_string())?;
        Ok((
            "runners:update_custom",
            "runners:update_custom",
            json!({
                "id": id,
                "name": ed.name.trim(),
                "kind": ed.kind,
                "root_dir": root_val,
                "exe_path": ed.exe_path.trim(),
                "working_dir": work_val,
                "args": args,
                "env_overrides": env_map,
                "data_dir_mode": ed.data_dir_mode,
                "notes": notes,
                "tags": tags,
            }),
        ))
    }
}

fn kind_meta(kind: RunnerKind) -> (&'static str, BadgeTone) {
    match kind {
        RunnerKind::HustlerParity => ("Hustler Parity", BadgeTone::Pink),
        RunnerKind::Vodka => ("VODKA", BadgeTone::Violet),
        RunnerKind::LarpDirect => ("larp Direct", BadgeTone::Teal),
        RunnerKind::CustomExe => ("Custom EXE", BadgeTone::Gold),
        RunnerKind::CustomCmd => ("Custom Script", BadgeTone::Coral),
    }
}

fn kind_long_label(kind: RunnerKind) -> &'static str {
    match kind {
        RunnerKind::HustlerParity => "Hustler Parity (PLAY.cmd + bin\\larp.exe)",
        RunnerKind::Vodka => "VODKA (vodka.exe run {game_exe} --execute)",
        RunnerKind::LarpDirect => "larp / LarpCity / VIctory Direct",
        RunnerKind::CustomExe => "Custom Native Executable (.exe)",
        RunnerKind::CustomCmd => "Custom Launcher Script (.cmd / .bat / .ps1)",
    }
}

fn source_meta(source: RunnerSource) -> (&'static str, BadgeTone) {
    match source {
        RunnerSource::Builtin => ("Built-in", BadgeTone::Teal),
        RunnerSource::Discovered => ("Auto-Discovered", BadgeTone::Violet),
        RunnerSource::Custom => ("Custom", BadgeTone::Gold),
    }
}

fn status_meta(status: RunnerStatus) -> (&'static str, BadgeTone) {
    match status {
        RunnerStatus::Ready => ("Ready", BadgeTone::Mint),
        RunnerStatus::MissingExecutable => ("Missing Executable", BadgeTone::Crimson),
        RunnerStatus::MissingGameDir => ("Missing Game Dir", BadgeTone::Gold),
        RunnerStatus::BusyOrUnreadable => ("Busy / Unreadable", BadgeTone::Gold),
        RunnerStatus::NeedsSetup => ("Needs Setup", BadgeTone::Gold),
    }
}

fn data_mode_badge(mode: DataDirMode, is_builtin: bool) -> (&'static str, BadgeTone) {
    match mode {
        DataDirMode::Shared if is_builtin => ("Primary Data (Shared)", BadgeTone::Teal),
        DataDirMode::Shared => ("Shared Data (Hustler)", BadgeTone::Gold),
        DataDirMode::RunnerLocal => ("Runner-Local", BadgeTone::Teal),
    }
}

fn serialize_env_map(map: &BTreeMap<String, String>) -> String {
    map.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_env_textarea(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for (idx, line) in text.lines().enumerate() {
        let raw = line.trim();
        if raw.is_empty() || raw.starts_with('#') || raw.starts_with(';') {
            continue;
        }
        let Some((k_raw, v_raw)) = raw.split_once('=') else {
            return Err(format!(
                "Environment line {} must be KEY=VALUE (\"{}\").",
                idx + 1,
                raw
            ));
        };
        let k = k_raw.trim();
        let v = v_raw.trim();
        if k.is_empty()
            || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            || k.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(true)
        {
            return Err(format!(
                "Invalid environment variable name \"{k}\" on line {}.",
                idx + 1
            ));
        }
        out.insert(k.to_string(), v.to_string());
    }
    Ok(out)
}

fn format_command_line(exe: &str, args: &[String]) -> String {
    let quote = |s: &str| {
        if s.chars().any(char::is_whitespace) && !(s.starts_with('"') && s.ends_with('"')) {
            format!("\"{s}\"")
        } else {
            s.to_string()
        }
    };
    let mut parts = Vec::with_capacity(1 + args.len());
    if !exe.is_empty() {
        parts.push(quote(exe));
    }
    for a in args {
        parts.push(quote(a));
    }
    parts.join(" ")
}

fn truncate_middle_or_end(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars || max_chars <= 4 {
        return s.to_string();
    }
    let keep = max_chars - 3;
    let prefix: String = s.chars().take(keep).collect();
    format!("{prefix}...")
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let units = ["KB", "MB", "GB", "TB"];
    let mut val = (bytes as f64) / 1024.0;
    let mut idx = 0usize;
    while val >= 1024.0 && idx < units.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    if val >= 100.0 {
        format!("{val:.0} {}", units[idx])
    } else {
        format!("{val:.1} {}", units[idx])
    }
}

fn format_short_timestamp(rfc3339: &str) -> String {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(rfc3339) {
        let local = dt.with_timezone(&chrono::Local);
        local.format("%Y-%m-%d %H:%M:%S").to_string()
    } else {
        rfc3339.to_string()
    }
}
