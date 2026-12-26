use crate::core::downloader::{DownloadKind, DownloadProgressEvent};
use crate::native_ui::ansi;
use crate::native_ui::bridge::RpcResponseMsg;
use crate::native_ui::modals::mod_install::{InstallOutcome, ModInstallModal, format_bytes};
use crate::native_ui::state::{Route, SharedAppState};
use crate::native_ui::views::LauncherView;
use crate::native_ui::widgets::BadgeTone;
use crate::native_ui::{theme, widgets};
use crate::services::mods::health::{IntegrityFileStatus, RuntimeHealth, RuntimeStatusKind, ViseIntegrityReport};
use crate::services::mods::mod_configs::ConfigFieldSchema;
use crate::services::mods::registry::{
    LoaderKind, ModConfigRef, ModOrigin, ModRecord, ModTransactionSummary, ModUpdateSource,
};
use crate::services::mods::updates::{
    EffectiveUpdateSource, ModUpdateCheckEntry, UpdateCheckStatus,
};
use crate::services::mods::usage_guides::{ModManagerUsageGuide, ModUsageGuide};
use egui::{
    Align2, Area, Color32, ComboBox, CornerRadius, Frame, Id, Margin, Order, Pos2, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, Window,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ModFilter {
    #[default]
    All,
    Bundles,
    HustlerNative,
    VisePlugin,
    ViseLuau,
    VisePackage,
    Disabled,
    Attention,
}

impl ModFilter {
    const ALL: &'static [ModFilter] = &[
        ModFilter::All,
        ModFilter::Bundles,
        ModFilter::HustlerNative,
        ModFilter::VisePlugin,
        ModFilter::ViseLuau,
        ModFilter::VisePackage,
        ModFilter::Disabled,
        ModFilter::Attention,
    ];

    fn label(self) -> &'static str {
        match self {
            ModFilter::All => "All",
            ModFilter::Bundles => "Bundles",
            ModFilter::HustlerNative => "Hustler Native",
            ModFilter::VisePlugin => "VISE Plugins",
            ModFilter::ViseLuau => "Luau Scripts",
            ModFilter::VisePackage => "Packages",
            ModFilter::Disabled => "Disabled",
            ModFilter::Attention => "Warnings & Updates",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ModSort {
    #[default]
    Health,
    Name,
    Layer,
    FileCount,
}

impl ModSort {
    fn label(self) -> &'static str {
        match self {
            ModSort::Health => "Sort: Health & Bundles",
            ModSort::Name => "Sort: Name A-Z",
            ModSort::Layer => "Sort: Loader Layer",
            ModSort::FileCount => "Sort: File Count",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DetailTab {
    Overview,
    HowToUse,
    Manifest,
}

#[derive(Debug, Clone)]
struct ModItemView {
    record: ModRecord,
    runtime_health: RuntimeHealth,
    effective_update_source: EffectiveUpdateSource,
    online_update: Option<ModUpdateCheckEntry>,
    has_curated_guide: bool,
    file_count: usize,
    total_bytes: u64,
    dependents: Vec<String>,
}

#[derive(Debug, Clone)]
struct DetailedFileItem {
    display_path: String,
    rel_path: String,
    root: String,
    role: String,
    toggle_mode: String,
    preserve_on_uninstall: bool,
    disabled_rel_path: Option<String>,
    size_bytes: u64,
    integrity: String,
}

#[derive(Debug, Clone)]
struct ModDetailsCacheEntry {
    files: Vec<DetailedFileItem>,
    enabled_dependents: Vec<String>,
    runtime_health: RuntimeHealth,
    usage_guide: Option<ModUsageGuide>,
    effective_update_source: Option<EffectiveUpdateSource>,
    online_update: Option<ModUpdateCheckEntry>,
}

#[derive(Debug, Clone, Default)]
struct ModsSummary {
    native_active: usize,
    plugins_active: usize,
    active_luau_scripts: usize,
    luau_max_scripts: u32,
    packages_active: usize,
    warnings: usize,
    failed: usize,
    updates: usize,
}

// ── Guardrail & Sub-Modal States ────────────────────────────────────────────

#[derive(Debug, Clone)]
struct TrueKeysDisablePrompt {
    mod_id: String,
    display_name: String,
}

#[derive(Debug, Clone)]
struct ReverseDepsPrompt {
    mod_id: String,
    display_name: String,
    dependent_mods: Vec<String>,
    message: String,
}

#[derive(Debug, Clone)]
struct ExternalBundleTogglePrompt {
    mod_id: String,
    display_name: String,
    target_enabled: bool,
}

#[derive(Debug, Clone)]
struct ExternalUninstallBlockedModal {
    display_name: String,
    manifest_path: String,
    backup_path: String,
}

#[derive(Debug, Clone)]
struct UninstallConfirmModal {
    mod_id: String,
    display_name: String,
    remove_user_data: bool,
}

#[derive(Debug, Clone)]
struct InactiveLoaderBanner {
    loader_id: String,
    reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfigViewMode {
    Fields,
    Raw,
    Diff,
}

#[derive(Debug, Clone)]
struct ModConfigEditorState {
    open: bool,
    mod_id: String,
    mod_name: String,
    configs: Vec<ModConfigRef>,
    selected_path: String,
    mode: ConfigViewMode,
    loading: bool,
    saving: bool,
    error: Option<String>,
    hot_reload: bool,
    game_closed_only: bool,
    has_hotkeys: bool,
    fg_compat_warning: Option<String>,
    ultrawide_conflict_warning: Option<String>,
    allow_live_reload: bool,
    fields: Vec<ConfigFieldSchema>,
    field_drafts: BTreeMap<String, String>,
    original_raw: String,
    draft_raw: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ViseFilter {
    #[default]
    All,
    Issues,
    Disabled,
    Preserved,
}

#[derive(Debug, Clone, Default)]
struct ViseIntegrityModalState {
    open: bool,
    loading: bool,
    error: Option<String>,
    report: Option<ViseIntegrityReport>,
    filter: ViseFilter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum GeneralGuideTab {
    #[default]
    Workflow,
    Hotkeys,
}

#[derive(Debug, Clone, Default)]
struct GeneralGuideModalState {
    open: bool,
    loading: bool,
    error: Option<String>,
    tab: GeneralGuideTab,
    search: String,
    guide: Option<ModManagerUsageGuide>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpdateSourceKindChoice {
    DefaultBuiltin,
    Github,
    Gitea,
    JsonManifest,
    Disabled,
}

#[derive(Debug, Clone)]
struct UpdateSourceModalState {
    mod_id: String,
    mod_name: String,
    mode: UpdateSourceKindChoice,
    repo: String,
    api_base: String,
    manifest_url: String,
    include_prereleases: bool,
    has_builtin: bool,
    builtin_label: String,
    saving: bool,
    error: Option<String>,
}

pub struct ModsView {
    loaded_once: bool,
    loading: bool,
    load_error: Option<String>,
    mods: Vec<ModItemView>,
    transactions: Vec<ModTransactionSummary>,
    summary: ModsSummary,

    // Online Mod Updates (Toggleable ON/OFF)
    online_updates_enabled: bool,
    last_update_check_utc: Option<String>,
    checking_updates: bool,
    toggling_online_updates: bool,
    active_mod_download: Option<DownloadProgressEvent>,

    filter: ModFilter,
    sort: ModSort,
    search: String,
    expanded_ids: BTreeSet<String>,
    detail_tabs: BTreeMap<String, DetailTab>,
    details_cache: BTreeMap<String, ModDetailsCacheEntry>,
    busy_mod_id: Option<String>,

    // Banners & Modals
    install_modal: ModInstallModal,
    screenshot_modal_opened: bool,
    screenshot_guide_mod_id: Option<String>,
    recent_rollback_banner: Option<(String, String)>, // (tx_id, mod_name)
    inactive_loader_banner: Option<InactiveLoaderBanner>,
    truekeys_prompt: Option<TrueKeysDisablePrompt>,
    reverse_deps_prompt: Option<ReverseDepsPrompt>,
    ext_toggle_prompt: Option<ExternalBundleTogglePrompt>,
    ext_uninstall_blocked: Option<ExternalUninstallBlockedModal>,
    uninstall_confirm: Option<UninstallConfirmModal>,
    pending_switch_kbm_hustler: bool,

    config_editor: Option<ModConfigEditorState>,
    vise_modal: ViseIntegrityModalState,
    rollback_modal_open: bool,
    general_guide_modal: GeneralGuideModalState,
    update_source_modal: Option<UpdateSourceModalState>,
}

impl Default for ModsView {
    fn default() -> Self {
        Self {
            loaded_once: false,
            loading: false,
            load_error: None,
            mods: Vec::new(),
            transactions: Vec::new(),
            summary: ModsSummary {
                luau_max_scripts: 64,
                ..Default::default()
            },
            online_updates_enabled: true,
            last_update_check_utc: None,
            checking_updates: false,
            toggling_online_updates: false,
            active_mod_download: None,
            filter: ModFilter::All,
            sort: ModSort::Health,
            search: String::new(),
            expanded_ids: BTreeSet::new(),
            detail_tabs: BTreeMap::new(),
            details_cache: BTreeMap::new(),
            busy_mod_id: None,
            install_modal: ModInstallModal::default(),
            screenshot_modal_opened: false,
            screenshot_guide_mod_id: None,
            recent_rollback_banner: None,
            inactive_loader_banner: None,
            truekeys_prompt: None,
            reverse_deps_prompt: None,
            ext_toggle_prompt: None,
            ext_uninstall_blocked: None,
            uninstall_confirm: None,
            pending_switch_kbm_hustler: false,
            config_editor: None,
            vise_modal: ViseIntegrityModalState::default(),
            rollback_modal_open: false,
            general_guide_modal: GeneralGuideModalState::default(),
            update_source_modal: None,
        }
    }
}

impl ModsView {
    fn request_list(&mut self, rescan: bool, state: &SharedAppState) {
        self.loading = true;
        self.load_error = None;
        let cmd = if rescan { "mods:rescan" } else { "mods:list" };
        let tag = if rescan { "mods:rescan" } else { "mods:list" };
        state.rpc.call(tag, cmd, json!({}));
    }

    fn consume_pending_drops(&mut self, state: &mut SharedAppState) {
        if state.pending_mod_drop_paths.is_empty() {
            return;
        }
        let dropped: Vec<String> = state
            .pending_mod_drop_paths
            .drain(..)
            .map(|p| p.display().to_string())
            .collect();
        self.install_modal.open_for_paths(dropped, state);
    }

    fn request_details(&self, mod_id: &str, state: &SharedAppState) {
        state.rpc.call(
            format!("mods:details:{mod_id}"),
            "mods:get_details",
            json!({ "mod_id": mod_id }),
        );
    }

    fn open_config_editor(&mut self, mod_id: &str, mod_name: &str, configs: Vec<ModConfigRef>, state: &SharedAppState) {
        let Some((path, hot_reload, has_hotkeys)) = configs
            .first()
            .map(|f| (f.path.clone(), f.hot_reload, f.has_hotkeys))
        else {
            return;
        };
        let game_closed_only = path.to_ascii_lowercase().contains("kerosene");
        self.config_editor = Some(ModConfigEditorState {
            open: true,
            mod_id: mod_id.to_string(),
            mod_name: mod_name.to_string(),
            configs,
            selected_path: path.clone(),
            mode: ConfigViewMode::Fields,
            loading: true,
            saving: false,
            error: None,
            hot_reload,
            game_closed_only,
            has_hotkeys,
            fg_compat_warning: None,
            ultrawide_conflict_warning: None,
            allow_live_reload: false,
            fields: Vec::new(),
            field_drafts: BTreeMap::new(),
            original_raw: String::new(),
            draft_raw: String::new(),
        });
        state.rpc.call(
            "mods:get_mod_config",
            "mods:get_mod_config",
            json!({ "mod_id": mod_id, "path": path }),
        );
    }

    fn open_vise_integrity(&mut self, state: &SharedAppState) {
        self.vise_modal.open = true;
        self.vise_modal.loading = true;
        self.vise_modal.error = None;
        state.rpc.call("mods:get_vise_integrity", "mods:get_vise_integrity", json!({}));
    }

    fn open_general_guide(&mut self, state: &SharedAppState) {
        self.general_guide_modal.open = true;
        self.general_guide_modal.loading = true;
        self.general_guide_modal.error = None;
        state.rpc.call("mods:get_usage_guide:general", "mods:get_usage_guide", json!({}));
    }

    fn open_update_source_modal(&mut self, item: &ModItemView) {
        let builtin = crate::services::mods::updates::builtin_update_source(&item.record.id);
        let (has_builtin, builtin_label) = match builtin {
            Some(ref b) => (true, crate::services::mods::updates::describe_update_source(b).0),
            None => (false, "None (not configured by default)".to_string()),
        };

        let mut mode = UpdateSourceKindChoice::DefaultBuiltin;
        let mut repo = String::new();
        let mut api_base = "https://git.gtahub.st".to_string();
        let mut manifest_url = String::new();
        let mut include_prereleases = false;

        if let Some(ref custom) = item.record.update_source {
            match custom {
                ModUpdateSource::GithubRelease {
                    repo: r,
                    include_prereleases: pre,
                } => {
                    mode = UpdateSourceKindChoice::Github;
                    repo = r.clone();
                    include_prereleases = *pre;
                }
                ModUpdateSource::GiteaRelease {
                    api_base: b,
                    repo: r,
                    include_prereleases: pre,
                } => {
                    mode = UpdateSourceKindChoice::Gitea;
                    api_base = b.clone();
                    repo = r.clone();
                    include_prereleases = *pre;
                }
                ModUpdateSource::JsonManifest { url } => {
                    mode = UpdateSourceKindChoice::JsonManifest;
                    manifest_url = url.clone();
                }
                ModUpdateSource::Disabled => {
                    mode = UpdateSourceKindChoice::Disabled;
                }
            }
        } else if let Some(ref b) = builtin {
            // Prefill hints from builtin when switching tabs
            match b {
                ModUpdateSource::GithubRelease {
                    repo: r,
                    include_prereleases: pre,
                } => {
                    repo = r.clone();
                    include_prereleases = *pre;
                }
                ModUpdateSource::GiteaRelease {
                    api_base: base,
                    repo: r,
                    include_prereleases: pre,
                } => {
                    api_base = base.clone();
                    repo = r.clone();
                    include_prereleases = *pre;
                }
                ModUpdateSource::JsonManifest { url } => {
                    manifest_url = url.clone();
                }
                ModUpdateSource::Disabled => {}
            }
        } else {
            mode = UpdateSourceKindChoice::Github;
        }

        self.update_source_modal = Some(UpdateSourceModalState {
            mod_id: item.record.id.clone(),
            mod_name: item.record.display_name.clone(),
            mode,
            repo,
            api_base,
            manifest_url,
            include_prereleases,
            has_builtin,
            builtin_label,
            saving: false,
            error: None,
        });
    }

    fn begin_toggle_mod(&mut self, item: &ModItemView, target_enabled: bool, state: &mut SharedAppState) {
        if state.is_game_running() {
            state.push_toast(
                BadgeTone::Gold,
                "Game Running",
                "Structural mod toggling is locked while Grand Theft Auto VI is running.",
            );
            return;
        }

        let id_low = item.record.id.to_ascii_lowercase();
        let is_truekeys = id_low.contains("truekeys")
            || item
                .record
                .owned_files
                .iter()
                .any(|f| f.rel_path.to_ascii_lowercase().ends_with("truekeys.dll"));

        if !target_enabled && is_truekeys {
            self.truekeys_prompt = Some(TrueKeysDisablePrompt {
                mod_id: item.record.id.clone(),
                display_name: item.record.display_name.clone(),
            });
            return;
        }

        if item.record.has_external_game_files {
            self.ext_toggle_prompt = Some(ExternalBundleTogglePrompt {
                mod_id: item.record.id.clone(),
                display_name: item.record.display_name.clone(),
                target_enabled,
            });
            return;
        }

        let known_deps = self
            .details_cache
            .get(&item.record.id)
            .map(|d| d.enabled_dependents.clone())
            .unwrap_or_else(|| item.dependents.clone());
        if !target_enabled && !known_deps.is_empty() {
            self.reverse_deps_prompt = Some(ReverseDepsPrompt {
                mod_id: item.record.id.clone(),
                display_name: item.record.display_name.clone(),
                message: format!(
                    "{} enabled mod(s) depend on {}. Disabling it may break them until re-enabled.",
                    known_deps.len(),
                    item.record.display_name
                ),
                dependent_mods: known_deps,
            });
            return;
        }

        self.dispatch_toggle(&item.record.id, target_enabled, false, state);
    }

    fn dispatch_toggle(
        &mut self,
        mod_id: &str,
        enabled: bool,
        force_deps: bool,
        state: &SharedAppState,
    ) {
        self.busy_mod_id = Some(mod_id.to_string());
        state.rpc.call(
            format!("mods:toggle:{mod_id}:{enabled}"),
            "mods:toggle",
            json!({
                "mod_id": mod_id,
                "enabled": enabled,
                "force_deps": force_deps,
            }),
        );
    }

    fn begin_uninstall_mod(&mut self, item: &ModItemView, state: &mut SharedAppState) {
        if state.is_game_running() {
            state.push_toast(
                BadgeTone::Gold,
                "Game Running",
                "Cannot uninstall mods while Grand Theft Auto VI is running.",
            );
            return;
        }
        if item.record.has_external_game_files {
            self.ext_uninstall_blocked = Some(ExternalUninstallBlockedModal {
                display_name: item.record.display_name.clone(),
                manifest_path: item
                    .record
                    .source
                    .external_manifest_path
                    .clone()
                    .unwrap_or_else(|| "bin\\mods\\WardrobeStudio-setup-state.json".to_string()),
                backup_path: item
                    .record
                    .source
                    .external_backup_path
                    .clone()
                    .unwrap_or_default(),
            });
            return;
        }
        if item.record.protected {
            state.push_toast(
                BadgeTone::Gold,
                "Protected Core Mod",
                format!("{} is protected to prevent breaking VISE/Hustler.", item.record.display_name),
            );
            return;
        }
        self.uninstall_confirm = Some(UninstallConfirmModal {
            mod_id: item.record.id.clone(),
            display_name: item.record.display_name.clone(),
            remove_user_data: false,
        });
    }

    fn count_for_filter(&self, flt: ModFilter) -> usize {
        self.mods
            .iter()
            .filter(|m| matches_filter(m, flt))
            .count()
    }

    fn filtered_indices(&self) -> Vec<usize> {
        let q = self.search.trim().to_ascii_lowercase();
        let mut indices: Vec<usize> = self
            .mods
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                if !matches_filter(m, self.filter) {
                    return false;
                }
                if !q.is_empty() {
                    let hit = m.record.display_name.to_ascii_lowercase().contains(&q)
                        || m.record.id.to_ascii_lowercase().contains(&q)
                        || m.record
                            .author
                            .as_deref()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .contains(&q)
                        || m.runtime_health
                            .summary
                            .as_deref()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .contains(&q)
                        || m.record
                            .owned_files
                            .iter()
                            .any(|f| f.rel_path.to_ascii_lowercase().contains(&q))
                        || m.record
                            .config_files
                            .iter()
                            .any(|c| c.path.to_ascii_lowercase().contains(&q));
                    if !hit {
                        return false;
                    }
                }
                true
            })
            .map(|(i, _)| i)
            .collect();

        indices.sort_by(|&ai, &bi| {
            let a = &self.mods[ai];
            let b = &self.mods[bi];
            match self.sort {
                ModSort::Name => a
                    .record
                    .display_name
                    .to_ascii_lowercase()
                    .cmp(&b.record.display_name.to_ascii_lowercase()),
                ModSort::Layer => loader_label(a.record.loader_kind)
                    .cmp(loader_label(b.record.loader_kind))
                    .then_with(|| a.record.display_name.cmp(&b.record.display_name)),
                ModSort::FileCount => b
                    .file_count
                    .cmp(&a.file_count)
                    .then_with(|| a.record.display_name.cmp(&b.record.display_name)),
                ModSort::Health => health_sort_rank(a)
                    .cmp(&health_sort_rank(b))
                    .then_with(|| {
                        a.record
                            .display_name
                            .to_ascii_lowercase()
                            .cmp(&b.record.display_name.to_ascii_lowercase())
                    }),
            }
        });
        indices
    }

    fn apply_list_payload(&mut self, val: &Value, is_rescan: bool, state: &mut SharedAppState) {
        let mut parsed_mods = Vec::new();
        if let Some(arr) = val.get("mods").and_then(|v| v.as_array()) {
            for entry in arr {
                let record: ModRecord = match serde_json::from_value(entry.clone()) {
                    Ok(r) => r,
                    Err(_) => continue,
                };
                // Read exact `runtime_health` key from `src/services/mods/mod.rs`!
                let runtime_health: RuntimeHealth = entry
                    .get("runtime_health")
                    .or_else(|| entry.get("runtime_status"))
                    .or_else(|| entry.get("health"))
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let file_count = entry
                    .get("file_count")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as usize)
                    .unwrap_or(record.owned_files.len());
                let total_bytes = entry
                    .get("total_bytes")
                    .and_then(|v| v.as_u64())
                    .unwrap_or_else(|| record.owned_files.iter().map(|f| f.size_bytes).sum());
                let effective_update_source: EffectiveUpdateSource = entry
                    .get("effective_update_source")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_else(|| crate::services::mods::updates::resolve_effective_source(&record));
                let online_update: Option<ModUpdateCheckEntry> = entry
                    .get("online_update")
                    .filter(|v| !v.is_null())
                    .and_then(|v| serde_json::from_value(v.clone()).ok());
                let has_curated_guide = entry
                    .get("has_curated_guide")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                parsed_mods.push(ModItemView {
                    record,
                    runtime_health,
                    effective_update_source,
                    online_update,
                    has_curated_guide,
                    file_count,
                    total_bytes,
                    dependents: Vec::new(),
                });
            }
        }

        if let Some(en) = val.get("online_updates_enabled").and_then(|v| v.as_bool()) {
            self.online_updates_enabled = en;
        }
        self.last_update_check_utc = val
            .get("last_update_check_utc")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        self.transactions = val
            .get("transactions")
            .and_then(|v| serde_json::from_value::<Vec<ModTransactionSummary>>(v.clone()).ok())
            .unwrap_or_default();

        let s = val.get("summary");
        let fallback_native = parsed_mods
            .iter()
            .filter(|m| m.record.enabled && m.record.loader_kind == LoaderKind::HustlerNative)
            .count();
        let fallback_plugins = parsed_mods
            .iter()
            .filter(|m| m.record.enabled && m.record.loader_kind == LoaderKind::VisePlugin)
            .count();
        let fallback_scripts = parsed_mods
            .iter()
            .filter(|m| m.record.enabled && m.record.loader_kind == LoaderKind::ViseLuau)
            .count();
        let fallback_pkgs = parsed_mods
            .iter()
            .filter(|m| {
                m.record.enabled
                    && (m.record.loader_kind == LoaderKind::VisePackage
                        || m.record.origin == ModOrigin::Vmod)
            })
            .count();
        let fallback_warn = parsed_mods
            .iter()
            .filter(|m| m.runtime_health.status == RuntimeStatusKind::Warning)
            .count();
        let fallback_fail = parsed_mods
            .iter()
            .filter(|m| m.runtime_health.status == RuntimeStatusKind::Failed)
            .count();
        let fallback_upd = parsed_mods
            .iter()
            .filter(|m| m.runtime_health.update_available.is_some())
            .count();

        let get_usize = |k: &str, fb: usize| -> usize {
            s.and_then(|obj| obj.get(k))
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .unwrap_or(fb)
        };

        self.summary = ModsSummary {
            native_active: get_usize("native_active", fallback_native),
            plugins_active: get_usize("plugins_active", fallback_plugins),
            active_luau_scripts: get_usize("active_luau_scripts", get_usize("scripts_active", fallback_scripts)),
            luau_max_scripts: s
                .and_then(|obj| obj.get("luau_max_scripts"))
                .and_then(|v| v.as_u64())
                .map(|n| n as u32)
                .unwrap_or(64)
                .max(1),
            packages_active: get_usize("packages_active", fallback_pkgs),
            warnings: get_usize("warnings", fallback_warn),
            failed: get_usize("failed", fallback_fail),
            updates: get_usize("updates", fallback_upd),
        };

        let enabled_total = parsed_mods.iter().filter(|m| m.record.enabled).count();
        state.nav_badges.mods_active = enabled_total;
        state.nav_badges.mods_warnings = self.summary.warnings + self.summary.failed;

        self.mods = parsed_mods;
        self.loaded_once = true;
        self.loading = false;
        self.load_error = None;

        if is_rescan {
            state.push_toast(
                BadgeTone::Mint,
                "Disk Rescanned",
                format!("Indexed {} mod(s) across all 6 layers.", self.mods.len()),
            );
        }

        // Open deterministic preview state if automated screenshot QA asked for `mod_install` or `how_to_use`
        if state.active_route == Route::Mods {
            if state.screenshot_state.as_deref() == Some("mod_install")
                && !self.screenshot_modal_opened
            {
                self.screenshot_modal_opened = true;
                self.install_modal.open_screenshot_preview();
                state.view_ready_for_screenshot = true;
            } else if state.screenshot_state.as_deref() == Some("how_to_use")
                && !self.screenshot_modal_opened
            {
                self.screenshot_modal_opened = true;
                // Prefer a flagship curated mod with rich hotkeys so the How to Use tab showcases keycaps
                let preferred = [
                    "homestead",
                    "kerosene",
                    "vice-hustling",
                    "love-lock",
                    "driving-overhaul",
                    "vise-core",
                ];
                let picked = preferred
                    .iter()
                    .find_map(|id| self.mods.iter().find(|m| m.record.id == *id))
                    .or_else(|| self.mods.first())
                    .map(|m| m.record.id.clone());
                if let Some(mid) = picked {
                    self.expanded_ids.clear();
                    self.expanded_ids.insert(mid.clone());
                    self.detail_tabs.insert(mid.clone(), DetailTab::HowToUse);
                    self.screenshot_guide_mod_id = Some(mid.clone());
                    self.request_details(&mid, state);
                } else {
                    state.view_ready_for_screenshot = true;
                }
            } else {
                state.view_ready_for_screenshot = true;
            }
        }
    }

    // ── Rendering Helpers ───────────────────────────────────────────────────

    fn render_telemetry_strip(&self, ui: &mut Ui) {
        let cap = self.summary.luau_max_scripts.max(1) as f32;
        let ratio = (self.summary.active_luau_scripts as f32 / cap).clamp(0.0, 1.0);
        let pct = (ratio * 100.0).round() as u32;
        let cap_col = if pct >= 90 {
            theme::accent_crimson()
        } else if pct >= 75 {
            theme::accent_gold()
        } else {
            theme::accent_teal()
        };
        let attention_total = self.summary.warnings + self.summary.failed + self.summary.updates;

        ui.columns(5, |cols| {
            stat_tile(
                &mut cols[0],
                "HUSTLER NATIVE",
                &self.summary.native_active.to_string(),
                "bin\\mods",
                BadgeTone::Teal,
                ".dll / .asi native loader",
                None,
            );
            stat_tile(
                &mut cols[1],
                "VISE PLUGINS",
                &self.summary.plugins_active.to_string(),
                "bin\\plugins",
                BadgeTone::Pink,
                "VISE + ViceHook .asi",
                None,
            );
            stat_tile(
                &mut cols[2],
                "LUAU SCRIPTS",
                &format!("{} / {}", self.summary.active_luau_scripts, self.summary.luau_max_scripts),
                &format!("{pct}%"),
                if pct >= 75 { BadgeTone::Gold } else { BadgeTone::Mint },
                "vise.ini max_scripts cap",
                Some((ratio, cap_col)),
            );
            stat_tile(
                &mut cols[3],
                "VISE PACKAGES",
                &self.summary.packages_active.to_string(),
                ".vmod / pkg",
                BadgeTone::Violet,
                "bin\\packages\\ isolated",
                None,
            );
            stat_tile(
                &mut cols[4],
                "HEALTH & UPDATES",
                &attention_total.to_string(),
                if self.summary.failed > 0 {
                    "Failed"
                } else if self.summary.warnings > 0 {
                    "Warn"
                } else if self.summary.updates > 0 {
                    "Updates"
                } else {
                    "Clean"
                },
                if self.summary.failed > 0 {
                    BadgeTone::Crimson
                } else if self.summary.warnings > 0 || self.summary.updates > 0 {
                    BadgeTone::Gold
                } else {
                    BadgeTone::Mint
                },
                &format!(
                    "{} warn, {} update(s)",
                    self.summary.warnings + self.summary.failed,
                    self.summary.updates
                ),
                None,
            );
        });
    }

    fn render_updates_and_guide_bar(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let border = if self.online_updates_enabled {
            theme::with_alpha(theme::accent_teal(), 115)
        } else {
            theme::with_alpha(theme::accent_gold(), 95)
        };
        Frame::new()
            .fill(theme::bg_surface_1())
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(theme::RADIUS_MD))
            .inner_margin(Margin::symmetric(14, 9))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Online Updates explicit ON / OFF switch
                    let mut en_val = self.online_updates_enabled;
                    let sw_resp =
                        widgets::toggle_switch(ui, &mut en_val, !self.toggling_online_updates);
                    if sw_resp.changed() {
                        self.toggling_online_updates = true;
                        self.online_updates_enabled = en_val;
                        state.rpc.call(
                            "mods:set_online_updates_enabled",
                            "mods:set_online_updates_enabled",
                            json!({ "enabled": en_val }),
                        );
                    }

                    ui.label(
                        RichText::new("Online Mod Updates")
                            .font(theme::font_semibold(12.5))
                            .color(theme::text_primary()),
                    );

                    if self.online_updates_enabled {
                        widgets::pill_badge(ui, "ON", BadgeTone::Mint);
                        let status_txt = if self.checking_updates {
                            "Checking configured upstream feeds...".to_string()
                        } else if let Some(ref ts) = self.last_update_check_utc {
                            format!("Last checked: {}", short_timestamp(ts))
                        } else {
                            "Ready (WinHTTP HTTPS-only, 6s timeout)".to_string()
                        };
                        ui.label(
                            RichText::new(status_txt)
                                .font(theme::font_mono(11.0))
                                .color(theme::text_muted()),
                        );
                    } else {
                        widgets::pill_badge(ui, "OFF (Offline - 0 Requests)", BadgeTone::Gold);
                        ui.label(
                            RichText::new("Strictly offline — zero outbound network checks")
                                .font(theme::font_body(11.5))
                                .color(theme::text_secondary()),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::accent_button(ui, "How to Use Mods", BadgeTone::Violet)
                            .clicked()
                        {
                            self.open_general_guide(state);
                        }

                        let can_check = self.online_updates_enabled && !self.checking_updates;
                        let lbl = if self.checking_updates {
                            "Checking..."
                        } else {
                            "Check Updates"
                        };
                        let check_btn = ui
                            .add_enabled(
                                can_check,
                                egui::Button::new(
                                    RichText::new(lbl)
                                        .font(theme::font_semibold(12.0))
                                        .color(if can_check {
                                            theme::accent_teal()
                                        } else {
                                            theme::text_muted()
                                        }),
                                )
                                .fill(if can_check {
                                    BadgeTone::Teal.fill()
                                } else {
                                    theme::bg_surface_2()
                                })
                                .stroke(Stroke::new(
                                    1.0,
                                    if can_check {
                                        BadgeTone::Teal.border()
                                    } else {
                                        theme::border_subtle()
                                    },
                                ))
                                .corner_radius(CornerRadius::same(8)),
                            )
                            .on_disabled_hover_text(if !self.online_updates_enabled {
                                "Online Mod Updates is OFF — toggle it ON to check GitHub/Forgejo/JSON feeds."
                            } else {
                                "Update check already in progress..."
                            });
                        if check_btn.clicked() {
                            self.checking_updates = true;
                            state.rpc.call("mods:check_updates", "mods:check_updates", json!({}));
                        }
                    });
                });
            });
    }

    fn render_dropzone_bar(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let running = state.is_game_running();
        let border = if running {
            theme::border_subtle()
        } else {
            theme::with_alpha(theme::accent_pink(), 130)
        };
        Frame::new()
            .fill(theme::bg_surface_1())
            .stroke(Stroke::new(1.2, border))
            .corner_radius(CornerRadius::same(theme::RADIUS_MD))
            .inner_margin(Margin::symmetric(14, 11))
            .show(ui, |ui| {
                let avail_w = ui.available_width();
                let left_w = (avail_w - 280.0).max(260.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(
                                RichText::new(if running {
                                    "Mod Installer Locked While Game Runs"
                                } else {
                                    "Drag & Drop Any Mod Archive, File, or Folder Onto This Window"
                                })
                                .font(theme::font_semibold(13.5))
                                .color(if running {
                                    theme::text_muted()
                                } else {
                                    theme::text_primary()
                                }),
                            );
                            ui.label(
                                RichText::new(
                                    "Supports .vmod, .zip, .7z, .dll, .asi (PE64 auto-classified), .luau, .dgtex, .ini - staged & collision-checked before writing.",
                                )
                                .font(theme::font_body(12.0))
                                .color(theme::text_secondary()),
                            );
                        },
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                !running,
                                egui::Button::new(
                                    RichText::new("Pick Mod Folder")
                                        .font(theme::font_semibold(12.0))
                                        .color(theme::text_primary()),
                                )
                                .fill(theme::bg_surface_2())
                                .stroke(Stroke::new(1.0, theme::border_strong()))
                                .corner_radius(CornerRadius::same(8)),
                            )
                            .clicked()
                        {
                            state.rpc.call(
                                "mods:pick_folder",
                                "app:pick_folder",
                                json!({ "title": "Select Unpacked Mod Folder or VISE Package" }),
                            );
                        }
                        if ui
                            .add_enabled(
                                !running,
                                egui::Button::new(
                                    RichText::new("Pick Archive / File")
                                        .font(theme::font_semibold(12.0))
                                        .color(theme::accent_pink()),
                                )
                                .fill(BadgeTone::Pink.fill())
                                .stroke(Stroke::new(1.0, BadgeTone::Pink.border()))
                                .corner_radius(CornerRadius::same(8)),
                            )
                            .clicked()
                        {
                            self.trigger_file_picker(state);
                        }
                    });
                });
            });
    }

    fn trigger_file_picker(&self, state: &SharedAppState) {
        state.rpc.call(
            "mods:pick_file",
            "app:pick_file",
            json!({
                "title": "Select Mod Archive or Loose Files (.vmod, .zip, .7z, .dll, .asi, .luau, .dgtex)",
                "multiple": true,
                "filters": [
                    { "name": "GTA6HUST Mods", "extensions": ["vmod", "zip", "7z", "dll", "asi", "luau", "dgtex", "ini"] },
                    { "name": "Archives (.vmod / .zip / .7z)", "extensions": ["vmod", "zip", "7z"] },
                    { "name": "Binaries & Scripts (.dll / .asi / .luau)", "extensions": ["dll", "asi", "luau"] }
                ]
            }),
        );
    }

    fn render_filter_toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for &flt in ModFilter::ALL {
                let cnt = self.count_for_filter(flt);
                let active = self.filter == flt;
                let fill = if active {
                    BadgeTone::Pink.fill()
                } else {
                    theme::bg_surface_1()
                };
                let stroke = if active {
                    Stroke::new(1.0, BadgeTone::Pink.border())
                } else {
                    Stroke::new(1.0, theme::border_subtle())
                };
                let txt = format!("{} ({cnt})", flt.label());
                let btn = egui::Button::new(
                    RichText::new(txt)
                        .font(if active {
                            theme::font_semibold(12.0)
                        } else {
                            theme::font_body(12.0)
                        })
                        .color(if active {
                            theme::text_primary()
                        } else {
                            theme::text_secondary()
                        }),
                )
                .fill(fill)
                .stroke(stroke)
                .corner_radius(CornerRadius::same(14));
                if ui.add(btn).clicked() {
                    self.filter = flt;
                }
            }
        });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.search)
                    .hint_text("Search mods, files, authors, or configs...")
                    .desired_width(300.0),
            );
            if !self.search.is_empty() && widgets::ghost_button(ui, "Clear").clicked() {
                self.search.clear();
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ComboBox::from_id_salt("mods_sort_combo")
                    .width(195.0)
                    .selected_text(self.sort.label())
                    .show_ui(ui, |ui| {
                        for opt in [
                            ModSort::Health,
                            ModSort::Name,
                            ModSort::Layer,
                            ModSort::FileCount,
                        ] {
                            ui.selectable_value(&mut self.sort, opt, opt.label());
                        }
                    });
            });
        });
    }

    fn render_mod_card(&mut self, ui: &mut Ui, idx: usize, state: &mut SharedAppState) {
        let item = self.mods[idx].clone();
        let mod_id = item.record.id.clone();
        let expanded = self.expanded_ids.contains(&mod_id);
        let running = state.is_game_running();
        let is_busy = self.busy_mod_id.as_deref() == Some(mod_id.as_str());
        let rt = self
            .details_cache
            .get(&mod_id)
            .map(|d| &d.runtime_health)
            .unwrap_or(&item.runtime_health)
            .clone();

        let accent = if !item.record.enabled {
            theme::border_subtle()
        } else {
            match rt.status {
                RuntimeStatusKind::Failed => theme::accent_crimson(),
                RuntimeStatusKind::Warning => theme::accent_gold(),
                _ if item.record.loader_kind == LoaderKind::MultiLayerBundle => theme::accent_pink(),
                _ if item.record.loader_kind == LoaderKind::HustlerNative => theme::accent_teal(),
                _ => theme::border_strong(),
            }
        };

        let mut want_toggle_expand = false;
        let mut want_open_guide = false;
        let mut want_open_manifest = false;
        let mut want_open_config = false;
        let mut want_uninstall = false;
        let mut want_open_release_url: Option<String> = None;
        let mut toggled_to: Option<bool> = None;

        widgets::accent_card(ui, accent, |ui| {
            ui.set_min_width(ui.available_width());
            let card_avail = ui.available_width();
            let right_reserve = if item.record.config_files.is_empty() { 265.0 } else { 348.0 };
            let title_col_w = (card_avail - right_reserve - 42.0).max(220.0);
            ui.horizontal(|ui| {
                // Expand chevron button (pure vector triangle, zero tofu!)
                let (chev_rect, chev_resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
                chev_resp.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::DisclosureTriangle,
                        true,
                        expanded,
                        format!("Toggle details for {}", item.record.display_name),
                    )
                });
                if ui.is_rect_visible(chev_rect) {
                    let bg = if chev_resp.hovered() {
                        theme::bg_surface_3()
                    } else {
                        theme::bg_surface_2()
                    };
                    ui.painter().rect_filled(chev_rect, CornerRadius::same(6), bg);
                    ui.painter().rect_stroke(
                        chev_rect,
                        CornerRadius::same(6),
                        Stroke::new(
                            1.0,
                            if chev_resp.hovered() {
                                theme::border_pink_glow()
                            } else {
                                theme::border_subtle()
                            },
                        ),
                        StrokeKind::Inside,
                    );
                    let c = chev_rect.center();
                    let pts = if expanded {
                        vec![
                            Pos2::new(c.x - 4.5, c.y - 2.0),
                            Pos2::new(c.x + 4.5, c.y - 2.0),
                            Pos2::new(c.x, c.y + 3.5),
                        ]
                    } else {
                        vec![
                            Pos2::new(c.x - 2.0, c.y - 4.5),
                            Pos2::new(c.x + 3.5, c.y),
                            Pos2::new(c.x - 2.0, c.y + 4.5),
                        ]
                    };
                    ui.painter()
                        .add(egui::Shape::convex_polygon(pts, theme::text_secondary(), Stroke::NONE));
                    crate::native_ui::accessibility::paint_focus_ring_if_focused(
                        ui,
                        &chev_resp,
                        CornerRadius::same(6),
                    );
                }
                if chev_resp.clicked() {
                    want_toggle_expand = true;
                }

                // Title & badges block (bounded width so right actions never clip at 1280x800)
                ui.allocate_ui_with_layout(
                    Vec2::new(title_col_w, 0.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.horizontal_wrapped(|ui| {
                            let name_resp = ui.add(
                                egui::Label::new(
                                    RichText::new(&item.record.display_name)
                                        .font(theme::font_semibold(14.5))
                                        .color(if item.record.enabled {
                                            theme::text_primary()
                                        } else {
                                            theme::text_secondary()
                                        }),
                                )
                                .sense(Sense::click()),
                            );
                            if name_resp.clicked() {
                                want_toggle_expand = true;
                            }

                            let ver_opt = item
                                .record
                                .version
                                .as_deref()
                                .or(rt.detected_version.as_deref());
                            if let Some(ver) = ver_opt {
                                if !ver.is_empty() {
                                    let clean_v = ver.trim_start_matches(['v', 'V']);
                                    ui.label(
                                        RichText::new(format!("v{clean_v}"))
                                            .font(theme::font_mono(11.0))
                                            .color(theme::text_muted()),
                                    );
                                }
                            }

                            widgets::pill_badge(
                                ui,
                                loader_label(item.record.loader_kind),
                                loader_tone(item.record.loader_kind),
                            );

                            let (h_lbl, h_tone) = health_badge(&item.record, &rt);
                            widgets::pill_badge(ui, h_lbl, h_tone);

                            // Clickable Update Available badge (online check OR runtime log)
                            let online_upd = self
                                .details_cache
                                .get(&mod_id)
                                .and_then(|d| d.online_update.as_ref())
                                .or(item.online_update.as_ref());
                            let eff_src = self
                                .details_cache
                                .get(&mod_id)
                                .and_then(|d| d.effective_update_source.as_ref())
                                .unwrap_or(&item.effective_update_source);

                            if let Some(ou) = online_upd {
                                if ou.status == UpdateCheckStatus::UpdateAvailable {
                                    let latest_v = ou.latest_version.as_deref().unwrap_or("new");
                                    let inst_v = ver_opt
                                        .or(ou.installed_version.as_deref())
                                        .unwrap_or("?");
                                    let lbl = format!(
                                        "Update {} -> {}",
                                        short_ver(inst_v),
                                        short_ver(latest_v)
                                    );
                                    if let Some(ref url) = ou.release_url.as_ref().or(eff_src.web_url.as_ref()) {
                                        let btn = ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(lbl)
                                                        .font(theme::font_semibold(10.5))
                                                        .color(theme::accent_gold()),
                                                )
                                                .fill(BadgeTone::Gold.fill())
                                                .stroke(Stroke::new(1.0, BadgeTone::Gold.border()))
                                                .corner_radius(CornerRadius::same(10)),
                                            )
                                            .on_hover_text(format!("Open release page: {url}"));
                                        if btn.clicked() {
                                            want_open_release_url = Some((*url).clone());
                                        }
                                    } else {
                                        widgets::pill_badge(ui, &lbl, BadgeTone::Gold);
                                    }
                                } else if ou.status == UpdateCheckStatus::UpToDate {
                                    widgets::pill_badge(ui, "Up to Date", BadgeTone::Mint);
                                } else if ou.status == UpdateCheckStatus::Error {
                                    widgets::pill_badge(ui, "Update Check Err", BadgeTone::Gold);
                                }
                            } else if let Some(ref upd) = rt.update_available {
                                let lbl = format!("Update {upd}");
                                if let Some(ref url) = eff_src.web_url {
                                    let btn = ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(lbl)
                                                    .font(theme::font_semibold(10.5))
                                                    .color(theme::accent_gold()),
                                            )
                                            .fill(BadgeTone::Gold.fill())
                                            .stroke(Stroke::new(1.0, BadgeTone::Gold.border()))
                                            .corner_radius(CornerRadius::same(10)),
                                        )
                                        .on_hover_text(format!("Open release page: {url}"));
                                    if btn.clicked() {
                                        want_open_release_url = Some(url.clone());
                                    }
                                } else {
                                    widgets::pill_badge(ui, &lbl, BadgeTone::Gold);
                                }
                            }
                            if let Some(hitch_us) = rt.perf_hitch_us {
                                if hitch_us > 0 {
                                    widgets::pill_badge(
                                        ui,
                                        &format!("Hitch {:.0} ms", hitch_us as f64 / 1000.0),
                                        BadgeTone::Gold,
                                    );
                                }
                            }
                            if item.record.protected {
                                widgets::pill_badge(ui, "Protected Core", BadgeTone::Violet);
                            }
                            if item.record.has_external_game_files {
                                widgets::pill_badge(ui, "External (<game> - Read-Only)", BadgeTone::Teal);
                            }
                        });

                        // Secondary telemetry & health summary line
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} file(s)  |  {}",
                                    item.file_count,
                                    format_bytes(item.total_bytes)
                                ))
                                .font(theme::font_mono(11.0))
                                .color(theme::text_muted()),
                            );
                            if !item.record.config_files.is_empty() {
                                ui.label(
                                    RichText::new(format!(
                                        "{} config(s)",
                                        item.record.config_files.len()
                                    ))
                                    .font(theme::font_body(11.5))
                                    .color(theme::text_secondary()),
                                );
                            }
                            if let Some(ref sum) = rt.summary {
                                if !sum.is_empty() {
                                    let col = match rt.status {
                                        RuntimeStatusKind::Failed => theme::accent_crimson(),
                                        RuntimeStatusKind::Warning => theme::accent_gold(),
                                        _ => theme::text_secondary(),
                                    };
                                    ui.label(RichText::new(sum).font(theme::font_body(11.5)).color(col));
                                }
                            }
                        });
                    },
                );

                // Right-aligned actions & toggle switch
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_toggle = !running
                        && !is_busy
                        && !(item.record.protected && item.record.id == "vise-core");
                    let mut enabled_val = item.record.enabled;
                    if widgets::toggle_switch(ui, &mut enabled_val, can_toggle).changed() {
                        toggled_to = Some(enabled_val);
                    }

                    if !item.record.protected {
                        let btn = if item.record.has_external_game_files {
                            widgets::ghost_button(ui, "External")
                        } else {
                            ui.add_enabled(
                                !running && !is_busy,
                                egui::Button::new(
                                    RichText::new("Uninstall")
                                        .font(theme::font_semibold(11.5))
                                        .color(theme::accent_crimson()),
                                )
                                .fill(BadgeTone::Crimson.fill())
                                .stroke(Stroke::new(1.0, BadgeTone::Crimson.border()))
                                .corner_radius(CornerRadius::same(7)),
                            )
                        };
                        if btn.clicked() {
                            want_uninstall = true;
                        }
                    }

                    if widgets::ghost_button(ui, "Manifest").clicked() {
                        want_open_manifest = true;
                    }

                    if widgets::ghost_button(ui, "How to Use")
                        .on_hover_text(if item.has_curated_guide {
                            "Open curated usage steps, in-game hotkeys & tips"
                        } else {
                            "Open usage instructions & auto-extracted README/header notes"
                        })
                        .clicked()
                    {
                        want_open_guide = true;
                    }

                    if !item.record.config_files.is_empty()
                        && widgets::secondary_button(ui, "Configure").clicked()
                    {
                        want_open_config = true;
                    }
                });
            });

            // Expanded Detail Pane
            if expanded {
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);
                self.render_mod_details(ui, &item, &rt, state);
            }
        });

        if want_toggle_expand {
            if expanded {
                self.expanded_ids.remove(&mod_id);
            } else {
                self.expanded_ids.insert(mod_id.clone());
                if !self.details_cache.contains_key(&mod_id) {
                    self.request_details(&mod_id, state);
                }
            }
        }
        if want_open_guide {
            self.detail_tabs.insert(mod_id.clone(), DetailTab::HowToUse);
            self.expanded_ids.insert(mod_id.clone());
            if !self.details_cache.contains_key(&mod_id) {
                self.request_details(&mod_id, state);
            }
        }
        if want_open_manifest {
            self.detail_tabs.insert(mod_id.clone(), DetailTab::Manifest);
            self.expanded_ids.insert(mod_id.clone());
            if !self.details_cache.contains_key(&mod_id) {
                self.request_details(&mod_id, state);
            }
        }
        if let Some(url) = want_open_release_url {
            state.rpc.call(
                "mods:open_release_url",
                "mods:open_release_url",
                json!({ "url": url }),
            );
        }
        if want_open_config {
            self.open_config_editor(
                &item.record.id,
                &item.record.display_name,
                item.record.config_files.clone(),
                state,
            );
        }
        if want_uninstall {
            self.begin_uninstall_mod(&item, state);
        }
        if let Some(target_en) = toggled_to {
            self.begin_toggle_mod(&item, target_en, state);
        }
    }

    fn render_mod_details(
        &mut self,
        ui: &mut Ui,
        item: &ModItemView,
        rt: &RuntimeHealth,
        state: &mut SharedAppState,
    ) {
        let mod_id = item.record.id.clone();
        let tab = self
            .detail_tabs
            .entry(mod_id.clone())
            .or_insert(DetailTab::Overview);

        widgets::segmented_control(
            ui,
            tab,
            &[
                (DetailTab::Overview, "Overview & Logs"),
                (DetailTab::HowToUse, "How to Use"),
                (DetailTab::Manifest, "File Manifest"),
            ],
            true,
        );
        let active_tab = *tab;
        ui.add_space(8.0);

        let cached = self.details_cache.get(&mod_id).cloned();

        match active_tab {
            DetailTab::Overview => {
                ui.columns(4, |cols| {
                    detail_kv(&mut cols[0], "ORIGIN", &format!("{:?}", item.record.origin));
                    detail_kv(&mut cols[1], "MOD ID", &item.record.id);
                    detail_kv(
                        &mut cols[2],
                        "AUTHOR",
                        item.record.author.as_deref().unwrap_or("-"),
                    );
                    detail_kv(
                        &mut cols[3],
                        "UPDATED",
                        &short_timestamp(&item.record.updated_at_utc),
                    );
                });

                // Per-Mod Update Source & Online Status Bar
                ui.add_space(6.0);
                let eff_src = cached
                    .as_ref()
                    .and_then(|c| c.effective_update_source.as_ref())
                    .unwrap_or(&item.effective_update_source);
                let online_upd = cached
                    .as_ref()
                    .and_then(|c| c.online_update.as_ref())
                    .or(item.online_update.as_ref());

                Frame::new()
                    .fill(theme::bg_surface_2())
                    .stroke(Stroke::new(1.0, theme::border_subtle()))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("Update Source:")
                                            .font(theme::font_semibold(11.5))
                                            .color(theme::text_muted()),
                                    );
                                    ui.label(
                                        RichText::new(&eff_src.display_label)
                                            .font(theme::font_mono(11.5))
                                            .color(theme::text_primary()),
                                    );
                                    if eff_src.is_custom {
                                        widgets::pill_badge(ui, "Custom", BadgeTone::Pink);
                                    } else if eff_src.is_builtin {
                                        widgets::pill_badge(ui, "Verified Built-In", BadgeTone::Teal);
                                    } else {
                                        widgets::pill_badge(ui, "Unconfigured", BadgeTone::Muted);
                                    }
                                });
                                if let Some(ou) = online_upd {
                                    if let Some(ref sum) = ou.summary {
                                        let col = match ou.status {
                                            UpdateCheckStatus::UpdateAvailable => theme::accent_gold(),
                                            UpdateCheckStatus::UpToDate => theme::accent_mint(),
                                            UpdateCheckStatus::Error => theme::accent_crimson(),
                                            _ => theme::text_secondary(),
                                        };
                                        ui.label(
                                            RichText::new(format!(
                                                "{sum}  (checked {})",
                                                short_timestamp(&ou.checked_at_utc)
                                            ))
                                            .font(theme::font_body(11.0))
                                            .color(col),
                                        );
                                    }
                                } else if !self.online_updates_enabled {
                                    ui.label(
                                        RichText::new("Online update checks are currently OFF in the Mod Manager toolbar.")
                                            .font(theme::font_body(11.0))
                                            .color(theme::text_muted()),
                                    );
                                }
                            });

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if widgets::secondary_button(ui, "Set Update Source").clicked() {
                                    self.open_update_source_modal(item);
                                }
                                let can_single_check = self.online_updates_enabled
                                    && !self.checking_updates
                                    && eff_src.source.is_some()
                                    && !matches!(eff_src.source, Some(ModUpdateSource::Disabled));
                                let has_downloadable = online_upd.is_some_and(|o| {
                                    o.download_url.is_some()
                                        || o.status == UpdateCheckStatus::UpdateAvailable
                                });
                                let mod_dl_busy = self
                                    .active_mod_download
                                    .as_ref()
                                    .is_some_and(|d| !d.done);
                                if self.online_updates_enabled && has_downloadable {
                                    let dl_btn = ui
                                        .add_enabled(
                                            !state.is_game_running() && !mod_dl_busy,
                                            egui::Button::new(
                                                RichText::new("Download Update")
                                                    .font(theme::font_semibold(11.5))
                                                    .color(if !state.is_game_running() && !mod_dl_busy {
                                                        theme::accent_pink()
                                                    } else {
                                                        theme::text_muted()
                                                    }),
                                            )
                                            .fill(BadgeTone::Pink.fill())
                                            .stroke(Stroke::new(1.0, BadgeTone::Pink.border()))
                                            .corner_radius(CornerRadius::same(7)),
                                        )
                                        .on_hover_text(
                                            "Download via multi-threaded HTTPS engine and open Mod Install Modal for collision preview & rollback",
                                        );
                                    if dl_btn.clicked() {
                                        let asset_url =
                                            online_upd.and_then(|o| o.download_url.clone());
                                        let expected_sha =
                                            online_upd.and_then(|o| o.expected_sha256.clone());
                                        let asset_name =
                                            online_upd.and_then(|o| o.asset_name.clone());
                                        state.rpc.call(
                                            "mods:download_update",
                                            "mods:download_update",
                                            json!({
                                                "mod_id": mod_id,
                                                "asset_url": asset_url,
                                                "asset_name": asset_name,
                                                "expected_sha256": expected_sha,
                                            }),
                                        );
                                    }
                                }
                                if ui
                                    .add_enabled(
                                        can_single_check,
                                        egui::Button::new(
                                            RichText::new("Check Now")
                                                .font(theme::font_semibold(11.5))
                                                .color(if can_single_check {
                                                    theme::accent_teal()
                                                } else {
                                                    theme::text_muted()
                                                }),
                                        )
                                        .fill(theme::bg_surface_1())
                                        .stroke(Stroke::new(1.0, theme::border_subtle()))
                                        .corner_radius(CornerRadius::same(7)),
                                    )
                                    .clicked()
                                {
                                    self.checking_updates = true;
                                    state.rpc.call(
                                        "mods:check_updates",
                                        "mods:check_updates",
                                        json!({ "mod_id": mod_id }),
                                    );
                                }
                                if let Some(url) = online_upd
                                    .and_then(|o| o.release_url.as_ref())
                                    .or(eff_src.web_url.as_ref())
                                {
                                    if widgets::ghost_button(ui, "Open Releases").clicked() {
                                        state.rpc.call(
                                            "mods:open_release_url",
                                            "mods:open_release_url",
                                            json!({ "url": url }),
                                        );
                                    }
                                }
                            });
                        });
                    });

                if item.record.has_external_game_files {
                    ui.add_space(6.0);
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Teal,
                        "External Game Files Protected (Read-Only <game>)",
                        "Toggle moves ONLY bin\\ DLL/ASI entry points; files inside <game>\\pack\\... remain strictly read-only. Use ws-setup to manage <game> files.",
                        None,
                    );
                }

                if !item.record.enabled
                    && (item.record.origin == ModOrigin::Vmod
                        || item.record.loader_kind == LoaderKind::VisePackage)
                {
                    ui.add_space(6.0);
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Gold,
                        "VISE Manifest Interop Note",
                        "Disabled in .disabled/ while keeping its .vise-mods-manifest.json ownership intact. CLI `vise-manage mod verify` will report relocated files missing until re-enabled.",
                        None,
                    );
                }

                let deps = &item.record.dependencies;
                let dependents = cached
                    .as_ref()
                    .map(|c| c.enabled_dependents.as_slice())
                    .unwrap_or(&[]);
                if !deps.is_empty() || !dependents.is_empty() {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if !deps.is_empty() {
                            ui.label(
                                RichText::new("Requires:")
                                    .font(theme::font_body(11.5))
                                    .color(theme::text_muted()),
                            );
                            for d in deps {
                                widgets::pill_badge(ui, d, BadgeTone::Violet);
                            }
                        }
                        if !dependents.is_empty() {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Required by:")
                                    .font(theme::font_body(11.5))
                                    .color(theme::text_muted()),
                            );
                            for d in dependents {
                                widgets::pill_badge(ui, d, BadgeTone::Pink);
                            }
                        }
                    });
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Runtime Health Log Snippets")
                            .font(theme::font_semibold(12.5))
                            .color(theme::text_primary()),
                    );
                    if let Some(src) = rt
                        .log_source
                        .as_deref()
                        .or_else(|| item.record.log_sources.first().map(|s| s.as_str()))
                    {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::ghost_button(ui, &format!("Open {src} in Diagnostics"))
                                .clicked()
                            {
                                state.navigate_to_subtab(Route::Diagnostics, "logs");
                            }
                        });
                    }
                });
                ui.add_space(4.0);

                Frame::new()
                    .fill(theme::bg_input())
                    .stroke(Stroke::new(1.0, theme::border_subtle()))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ScrollArea::vertical()
                            .id_salt(format!("mod_logs_{mod_id}"))
                            .max_height(145.0)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                if rt.last_log_lines.is_empty() {
                                    ui.label(
                                        RichText::new(
                                            "No recent runtime log snippets recorded for this mod yet.",
                                        )
                                        .font(theme::font_mono(11.5))
                                        .color(theme::text_muted()),
                                    );
                                } else {
                                    for line in rt.last_log_lines.iter().take(40) {
                                        let job = ansi::ansi_line_to_layout_job(
                                            line,
                                            11.5,
                                            theme::text_secondary(),
                                        );
                                        ui.label(job);
                                    }
                                }
                            });
                    });
            }
            DetailTab::HowToUse => {
                if let Some(guide) = cached.as_ref().and_then(|c| c.usage_guide.as_ref()) {
                    // Quick-Start Activation Banner
                    widgets::callout_banner(
                        ui,
                        if guide.curated {
                            BadgeTone::Teal
                        } else {
                            BadgeTone::Violet
                        },
                        if guide.curated {
                            "How to Activate & Open In-Game (Curated Guide)"
                        } else {
                            "How to Activate & Open (Auto-Extracted Guide)"
                        },
                        &guide.how_to_open,
                        None,
                    );

                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(&guide.summary)
                            .font(theme::font_body(12.5))
                            .color(theme::text_secondary()),
                    );

                    // In-Game Hotkeys with Crisp Keycaps
                    if !guide.hotkeys.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("In-Game Hotkeys & Controls")
                                .font(theme::font_semibold(12.5))
                                .color(theme::text_primary()),
                        );
                        ui.add_space(4.0);
                        Frame::new()
                            .fill(theme::bg_surface_2())
                            .stroke(Stroke::new(1.0, theme::border_subtle()))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                for (i, hk) in guide.hotkeys.iter().enumerate() {
                                    if i > 0 {
                                        ui.add_space(4.0);
                                    }
                                    ui.horizontal_wrapped(|ui| {
                                        paint_keycap_combo(ui, &hk.keys);
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(&hk.action)
                                                .font(theme::font_body(12.0))
                                                .color(theme::text_primary()),
                                        );
                                        if let Some(ref ctx_lbl) = hk.context {
                                            widgets::pill_badge(ui, ctx_lbl, BadgeTone::Neutral);
                                        }
                                    });
                                }
                            });
                    }

                    // Step-by-Step Usage
                    if !guide.steps.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("Step-by-Step Usage")
                                .font(theme::font_semibold(12.5))
                                .color(theme::text_primary()),
                        );
                        ui.add_space(4.0);
                        Frame::new()
                            .fill(theme::bg_input())
                            .stroke(Stroke::new(1.0, theme::border_subtle()))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                for (idx, step) in guide.steps.iter().enumerate() {
                                    ui.horizontal_wrapped(|ui| {
                                        widgets::pill_badge(
                                            ui,
                                            &format!("{}", idx + 1),
                                            BadgeTone::Pink,
                                        );
                                        ui.label(
                                            RichText::new(step)
                                                .font(theme::font_body(12.0))
                                                .color(theme::text_primary()),
                                        );
                                    });
                                    if idx + 1 < guide.steps.len() {
                                        ui.add_space(3.0);
                                    }
                                }
                            });
                    }

                    // Prerequisites & Config Hint
                    if !guide.prerequisites.is_empty() || guide.config_hint.is_some() {
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            if !guide.prerequisites.is_empty() {
                                ui.label(
                                    RichText::new("Prerequisites:")
                                        .font(theme::font_semibold(11.5))
                                        .color(theme::text_muted()),
                                );
                                for p in &guide.prerequisites {
                                    widgets::pill_badge(ui, p, BadgeTone::Violet);
                                }
                            }
                        });
                        if let Some(ref ch) = guide.config_hint {
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("Config:")
                                        .font(theme::font_semibold(11.5))
                                        .color(theme::text_muted()),
                                );
                                ui.label(
                                    RichText::new(ch)
                                        .font(theme::font_mono(11.5))
                                        .color(theme::accent_teal()),
                                );
                                if !item.record.config_files.is_empty()
                                    && widgets::ghost_button(ui, "Open Config Editor").clicked()
                                {
                                    self.open_config_editor(
                                        &item.record.id,
                                        &item.record.display_name,
                                        item.record.config_files.clone(),
                                        state,
                                    );
                                }
                            });
                        }
                    }

                    // Pro Tips
                    if !guide.tips.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("Tips & Notes")
                                .font(theme::font_semibold(12.0))
                                .color(theme::accent_gold()),
                        );
                        for tip in &guide.tips {
                            ui.label(
                                RichText::new(format!("- {tip}"))
                                    .font(theme::font_body(11.5))
                                    .color(theme::text_secondary()),
                            );
                        }
                    }

                    // Discovered README / Docs & Extracted Header Comments
                    if !guide.doc_files.is_empty() || !guide.extracted_notes.is_empty() {
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new("Installed Docs & Auto-Extracted Notes")
                                    .font(theme::font_semibold(12.0))
                                    .color(theme::text_primary()),
                            );
                            for doc in &guide.doc_files {
                                if widgets::secondary_button(
                                    ui,
                                    &format!("Open {} ({})", doc.label, format_bytes(doc.size_bytes)),
                                )
                                .clicked()
                                {
                                    state.rpc.call(
                                        "mods:open_doc",
                                        "app:open_path",
                                        json!({ "path": doc.rel_path }),
                                    );
                                }
                            }
                        });
                        if !guide.extracted_notes.is_empty() {
                            ui.add_space(4.0);
                            Frame::new()
                                .fill(theme::bg_input())
                                .stroke(Stroke::new(1.0, theme::border_subtle()))
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(9, 6))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    for note in guide.extracted_notes.iter().take(6) {
                                        ui.label(
                                            RichText::new(format!("> {note}"))
                                                .font(theme::font_mono(11.0))
                                                .color(theme::text_secondary()),
                                        );
                                    }
                                });
                        }
                    }
                } else {
                    widgets::loading_spinner_row(
                        ui,
                        "Loading mod instructions, hotkeys & README excerpts...",
                    );
                }
            }
            DetailTab::Manifest => {
                if let Some(ref det) = cached {
                    if det.files.is_empty() {
                        ui.label(
                            RichText::new("No manifest files recorded.")
                                .font(theme::font_body(12.0))
                                .color(theme::text_muted()),
                        );
                    } else {
                        Frame::new()
                            .fill(theme::bg_input())
                            .stroke(Stroke::new(1.0, theme::border_subtle()))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                ScrollArea::vertical()
                                    .id_salt(format!("mod_manifest_{mod_id}"))
                                    .max_height(240.0)
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        for f in &det.files {
                                            let is_ext = f.root == "game";
                                            let is_data = f.role == "data"
                                                || f.rel_path.contains(".data");
                                            let (t_lbl, t_tone) = if is_ext {
                                                ("External (<game> - Read-Only)", BadgeTone::Teal)
                                            } else if is_data || f.preserve_on_uninstall {
                                                ("Preserved (.data)", BadgeTone::Teal)
                                            } else if f.toggle_mode == "quarantine" {
                                                (".launcher/disabled-staging/", BadgeTone::Violet)
                                            } else if f.toggle_mode == "stay" {
                                                ("Stays in place", BadgeTone::Muted)
                                            } else {
                                                (".disabled/", BadgeTone::Neutral)
                                            };

                                            let (i_lbl, i_tone) = if is_ext {
                                                ("Read-Only", BadgeTone::Teal)
                                            } else {
                                                match f.integrity.as_str() {
                                                    "clean" => ("SHA-256 Clean", BadgeTone::Mint),
                                                    "modified" => ("Modified", BadgeTone::Gold),
                                                    "missing" => ("Missing", BadgeTone::Crimson),
                                                    _ => ("Tracked", BadgeTone::Neutral),
                                                }
                                            };

                                            let path_text = if let Some(ref dis) = f.disabled_rel_path {
                                                format!("{}  ->  {}", f.display_path, dis)
                                            } else {
                                                f.display_path.clone()
                                            };

                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(&path_text)
                                                        .font(theme::font_mono(11.5))
                                                        .color(theme::text_primary()),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        if !is_ext
                                                            && widgets::ghost_button(ui, "Reveal")
                                                                .clicked()
                                                        {
                                                            state.rpc.call(
                                                                "mods:reveal",
                                                                "app:reveal_in_explorer",
                                                                json!({ "path": f.display_path }),
                                                            );
                                                        }
                                                        ui.label(
                                                            RichText::new(format_bytes(f.size_bytes))
                                                                .font(theme::font_mono(11.0))
                                                                .color(theme::text_muted()),
                                                        );
                                                        widgets::pill_badge(ui, i_lbl, i_tone);
                                                        widgets::pill_badge(ui, t_lbl, t_tone);
                                                        widgets::pill_badge(
                                                            ui,
                                                            &f.role,
                                                            BadgeTone::Neutral,
                                                        );
                                                    },
                                                );
                                            });
                                            ui.add_space(3.0);
                                        }
                                    });
                            });
                    }
                } else {
                    widgets::loading_spinner_row(ui, "Inspecting file manifest & SHA-256 status...");
                }
            }
        }
    }

    // ── Secondary Modals (Guardrails, Config Editor, VISE Doctor, Rollback) ─

    fn show_guardrail_modals(&mut self, ctx: &egui::Context, state: &mut SharedAppState) {
        // 1. TrueKeys Disable -> Dead KBM Guard Modal
        if let Some(prompt) = self.truekeys_prompt.clone() {
            paint_backdrop(ctx, "truekeys_disable_backdrop");
            let mut close = false;
            let mut do_toggle: Option<bool> = None; // Some(also_enable_hustler)
            Window::new(format!("Disable {}?", prompt.display_name))
                .id(Id::unique("truekeys_disable_win"))
                .order(Order::Foreground)
                .fade_in(false)
                .frame(modal_window_frame(ctx))
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(Vec2::new(540.0, 230.0))
                .show(ctx, |ui| {
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Gold,
                        "Dead KBM Protection",
                        "TrueKeys writes Enabled = 0 in bindings.ini while active. Disabling truekeys.dll without re-enabling Hustler Built-In KBM will leave keyboard & mouse disabled on next boot.",
                        None,
                    );
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if widgets::ghost_button(ui, "Cancel").clicked() {
                            close = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::accent_button(
                                ui,
                                "Disable & Enable Built-In KBM",
                                BadgeTone::Teal,
                            )
                            .clicked()
                            {
                                do_toggle = Some(true);
                                close = true;
                            }
                            if widgets::secondary_button(ui, "Disable Only").clicked() {
                                do_toggle = Some(false);
                                close = true;
                            }
                        });
                    });
                });
            if let Some(enable_kbm) = do_toggle {
                self.pending_switch_kbm_hustler = enable_kbm;
                self.dispatch_toggle(&prompt.mod_id, false, false, state);
            }
            if close {
                self.truekeys_prompt = None;
            }
        }

        // 2. Reverse-Dependency Confirm Modal
        if let Some(prompt) = self.reverse_deps_prompt.clone() {
            paint_backdrop(ctx, "rev_deps_backdrop");
            let mut close = false;
            let mut confirm = false;
            Window::new(format!("Disable {}?", prompt.display_name))
                .id(Id::unique("rev_deps_win"))
                .order(Order::Foreground)
                .fade_in(false)
                .frame(modal_window_frame(ctx))
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(Vec2::new(520.0, 240.0))
                .show(ctx, |ui| {
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Gold,
                        "Active Dependents Detected",
                        &prompt.message,
                        None,
                    );
                    if !prompt.dependent_mods.is_empty() {
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            for d in &prompt.dependent_mods {
                                widgets::pill_badge(ui, d, BadgeTone::Pink);
                            }
                        });
                    }
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if widgets::ghost_button(ui, "Cancel").clicked() {
                            close = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::accent_button(ui, "Disable Anyway", BadgeTone::Gold)
                                .clicked()
                            {
                                confirm = true;
                                close = true;
                            }
                        });
                    });
                });
            if confirm {
                self.dispatch_toggle(&prompt.mod_id, false, true, state);
            }
            if close {
                self.reverse_deps_prompt = None;
            }
        }

        // 3. External <game> Bundle Toggle Notice
        if let Some(prompt) = self.ext_toggle_prompt.clone() {
            paint_backdrop(ctx, "ext_toggle_backdrop");
            let mut close = false;
            let mut confirm = false;
            let verb = if prompt.target_enabled { "Enable" } else { "Disable" };
            Window::new(format!("{verb} {} (bin\\ Entry Points Only)", prompt.display_name))
                .id(Id::unique("ext_toggle_win"))
                .order(Order::Foreground)
                .fade_in(false)
                .frame(modal_window_frame(ctx))
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(Vec2::new(530.0, 220.0))
                .show(ctx, |ui| {
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Teal,
                        "Read-Only <game> Directory Invariant",
                        "This bundle also references external files under <game>\\pack\\.... Toggling moves ONLY its bin\\ DLL/ASI entry points and leaves your game directory 100% untouched.",
                        None,
                    );
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if widgets::ghost_button(ui, "Cancel").clicked() {
                            close = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::accent_button(
                                ui,
                                &format!("{verb} Entry Points"),
                                BadgeTone::Teal,
                            )
                            .clicked()
                            {
                                confirm = true;
                                close = true;
                            }
                        });
                    });
                });
            if confirm {
                self.dispatch_toggle(&prompt.mod_id, prompt.target_enabled, false, state);
            }
            if close {
                self.ext_toggle_prompt = None;
            }
        }

        // 4. External <game> Uninstall Blocked Modal (403 EXTERNAL_GAME_FILES)
        if let Some(info) = self.ext_uninstall_blocked.clone() {
            paint_backdrop(ctx, "ext_uninstall_backdrop");
            let mut close = false;
            Window::new(format!("Cannot Uninstall {} Automatically", info.display_name))
                .id(Id::unique("ext_uninstall_win"))
                .order(Order::Foreground)
                .fade_in(false)
                .frame(modal_window_frame(ctx))
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(Vec2::new(560.0, 270.0))
                .show(ctx, |ui| {
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Crimson,
                        "Read-Only <game> Protection Active (403 EXTERNAL_GAME_FILES)",
                        &format!(
                            "{} tracks files inside your game folder (<game>\\pack\\...). By design, the launcher NEVER creates, edits, or deletes files inside game-dir.txt.",
                            info.display_name
                        ),
                        None,
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Use the external installer (ws-setup) to manage or remove files inside your game folder.")
                            .font(theme::font_body(12.5))
                            .color(theme::text_secondary()),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("External manifest: {}", info.manifest_path))
                            .font(theme::font_mono(11.5))
                            .color(theme::text_muted()),
                    );
                    if !info.backup_path.is_empty() {
                        ui.label(
                            RichText::new(format!("Recorded backup: {}", info.backup_path))
                                .font(theme::font_mono(11.5))
                                .color(theme::text_muted()),
                        );
                    }
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if widgets::secondary_button(ui, "Reveal Manifest in Explorer").clicked() {
                            state.rpc.call(
                                "mods:reveal",
                                "app:reveal_in_explorer",
                                json!({ "path": info.manifest_path }),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::accent_button(ui, "Close", BadgeTone::Pink).clicked() {
                                close = true;
                            }
                        });
                    });
                });
            if close {
                self.ext_uninstall_blocked = None;
            }
        }

        // 5. Standard Clean Uninstall Confirmation Modal
        if let Some(mut modal) = self.uninstall_confirm.clone() {
            paint_backdrop(ctx, "uninstall_confirm_backdrop");
            let mut close = false;
            let mut confirm = false;
            Window::new(format!("Uninstall {}?", modal.display_name))
                .id(Id::unique("uninstall_confirm_win"))
                .order(Order::Foreground)
                .fade_in(false)
                .frame(modal_window_frame(ctx))
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(Vec2::new(540.0, 250.0))
                .show(ctx, |ui| {
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Teal,
                        "Non-Destructive SHA-256 Verified Uninstall",
                        "Only files matching their installed SHA-256 hash are deleted by default. User-edited configs and scripts\\.data\\ save files stay safe unless opted in below.",
                        None,
                    );
                    ui.add_space(10.0);
                    ui.checkbox(
                        &mut modal.remove_user_data,
                        RichText::new(
                            "Also delete user-edited config files and persistent .data/ state (not recommended)",
                        )
                        .font(theme::font_body(12.0))
                        .color(theme::text_secondary()),
                    );
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if widgets::ghost_button(ui, "Cancel").clicked() {
                            close = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::danger_button(ui, "Uninstall Mod").clicked() {
                                confirm = true;
                                close = true;
                            }
                        });
                    });
                });
            if confirm {
                self.busy_mod_id = Some(modal.mod_id.clone());
                state.rpc.call(
                    format!("mods:uninstall:{}", modal.mod_id),
                    "mods:uninstall",
                    json!({
                        "mod_id": modal.mod_id,
                        "remove_user_data": modal.remove_user_data,
                    }),
                );
            }
            if close {
                self.uninstall_confirm = None;
            } else {
                self.uninstall_confirm = Some(modal);
            }
        }
    }

    fn show_config_editor_modal(&mut self, ctx: &egui::Context, state: &mut SharedAppState) {
        let Some(mut ed) = self.config_editor.take() else {
            return;
        };
        if !ed.open {
            return;
        }

        paint_backdrop(ctx, "mod_config_backdrop");
        let screen = ctx.content_rect();
        let w = (screen.width() - 80.0).clamp(620.0, 780.0);
        let h = (screen.height() - 80.0).clamp(480.0, 660.0);

        let running = state.is_game_running();
        let locked = running && (!ed.hot_reload || ed.game_closed_only || !ed.allow_live_reload);

        let mut close_modal = false;
        let mut switch_to_path: Option<String> = None;
        let mut jump_controls = false;
        let mut request_save = false;

        Window::new(format!("Configure - {}", ed.mod_name))
            .id(Id::unique("mod_config_editor_win"))
            .order(Order::Foreground)
            .fade_in(false)
            .frame(modal_window_frame(ctx))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(w, h))
            .show(ctx, |ui| {
                // Multi-file selector tabs
                if ed.configs.len() > 1 {
                    ui.horizontal_wrapped(|ui| {
                        for c in &ed.configs {
                            let active = c.path == ed.selected_path;
                            let btn = egui::Button::new(
                                RichText::new(&c.label)
                                    .font(theme::font_semibold(12.0))
                                    .color(if active {
                                        theme::text_primary()
                                    } else {
                                        theme::text_secondary()
                                    }),
                            )
                            .fill(if active {
                                BadgeTone::Pink.fill()
                            } else {
                                theme::bg_surface_2()
                            })
                            .stroke(Stroke::new(
                                1.0,
                                if active {
                                    BadgeTone::Pink.border()
                                } else {
                                    theme::border_subtle()
                                },
                            ))
                            .corner_radius(CornerRadius::same(12));
                            if ui.add(btn).clicked() && !active {
                                switch_to_path = Some(c.path.clone());
                            }
                        }
                    });
                    ui.add_space(6.0);
                }

                // Timing pill + path + view mode switch
                ui.horizontal(|ui| {
                    let (t_lbl, t_tone) = if ed.game_closed_only {
                        ("Game Closed Only", BadgeTone::Crimson)
                    } else if ed.hot_reload {
                        ("Hot Reload", BadgeTone::Teal)
                    } else {
                        ("Restart Required", BadgeTone::Gold)
                    };
                    widgets::pill_badge(ui, t_lbl, t_tone);
                    ui.label(
                        RichText::new(&ed.selected_path)
                            .font(theme::font_mono(11.5))
                            .color(theme::text_muted()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        widgets::segmented_control(
                            ui,
                            &mut ed.mode,
                            &[
                                (ConfigViewMode::Fields, "Fields"),
                                (ConfigViewMode::Raw, "Raw"),
                                (ConfigViewMode::Diff, "Diff"),
                            ],
                            true,
                        );
                    });
                });

                if ed.has_hotkeys {
                    ui.add_space(6.0);
                    if widgets::callout_banner(
                        ui,
                        BadgeTone::Teal,
                        "Unified Conflict Checking Available",
                        "This config contains hotkey or gamepad bindings that cross-index with TrueKeys and Hustler reserved keys.",
                        Some("Manage Hotkeys in Controls Lab"),
                    ) {
                        jump_controls = true;
                        close_modal = true;
                    }
                }

                if let Some(ref fg_warn) = ed.fg_compat_warning {
                    ui.add_space(6.0);
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Gold,
                        "DLSS Frame Generation Compatibility Guard",
                        fg_warn,
                        None,
                    );
                }

                if let Some(ref uw_warn) = ed.ultrawide_conflict_warning {
                    ui.add_space(6.0);
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Gold,
                        "Built-In Hustler Ultrawide Patch Conflict Notice",
                        uw_warn,
                        None,
                    );
                }

                if running {
                    ui.add_space(6.0);
                    if ed.hot_reload && !ed.game_closed_only {
                        Frame::new()
                            .fill(BadgeTone::Gold.fill())
                            .stroke(Stroke::new(1.0, BadgeTone::Gold.border()))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(
                                            RichText::new("Game Running - Live-Reload Opt-In")
                                                .font(theme::font_semibold(12.5))
                                                .color(theme::accent_gold()),
                                        );
                                        ui.label(
                                            RichText::new("Locked by default while larp.exe runs. Unlock only to hot-reload eligible keys live.")
                                                .font(theme::font_body(11.5))
                                                .color(theme::text_secondary()),
                                        );
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            widgets::toggle_switch(
                                                ui,
                                                &mut ed.allow_live_reload,
                                                true,
                                            );
                                        },
                                    );
                                });
                            });
                    } else {
                        widgets::callout_banner(
                            ui,
                            BadgeTone::Crimson,
                            "Locked While Running (423 LOCKED)",
                            "This config requires a game restart or game closed and cannot be written while Grand Theft Auto VI is running.",
                            None,
                        );
                    }
                }

                ui.add_space(8.0);
                let body_h = (h - 215.0).max(200.0);
                ScrollArea::vertical()
                    .id_salt("mod_cfg_body_scroll")
                    .max_height(body_h)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        if ed.loading {
                            widgets::loading_spinner_row(ui, "Reading config file...");
                        } else if let Some(ref err) = ed.error {
                            widgets::callout_banner(ui, BadgeTone::Crimson, "Load Error", err, None);
                        } else {
                            match ed.mode {
                                ConfigViewMode::Fields => {
                                    if ed.fields.is_empty() {
                                        widgets::callout_banner(
                                            ui,
                                            BadgeTone::Teal,
                                            "No Structured Fields",
                                            "Switch to Raw view to inspect or edit this config directly.",
                                            None,
                                        );
                                    } else {
                                        let mut last_sec: Option<String> = None;
                                        for f in &ed.fields {
                                            if f.section != last_sec {
                                                if let Some(ref sec) = f.section {
                                                    ui.add_space(4.0);
                                                    ui.label(
                                                        RichText::new(format!("[{sec}]"))
                                                            .font(theme::font_mono(11.5))
                                                            .color(theme::accent_teal()),
                                                    );
                                                }
                                                last_sec = f.section.clone();
                                            }
                                            let map_key = format!(
                                                "{}::{}",
                                                f.section.as_deref().unwrap_or(""),
                                                f.key
                                            );
                                            let draft_val = ed
                                                .field_drafts
                                                .entry(map_key.clone())
                                                .or_insert_with(|| f.value.clone());
                                            let modified = *draft_val != f.value;
                                            let key_locked =
                                                locked || ed.saving || (running && !f.hot_reload);

                                            Frame::new()
                                                .fill(theme::bg_surface_2())
                                                .stroke(Stroke::new(
                                                    1.0,
                                                    if modified {
                                                        theme::accent_teal()
                                                    } else {
                                                        theme::border_subtle()
                                                    },
                                                ))
                                                .corner_radius(CornerRadius::same(7))
                                                .inner_margin(Margin::symmetric(10, 7))
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.vertical(|ui| {
                                                            ui.horizontal_wrapped(|ui| {
                                                                ui.label(
                                                                    RichText::new(if !f.label.is_empty() {
                                                                        &f.label
                                                                    } else {
                                                                        &f.key
                                                                    })
                                                                    .font(theme::font_semibold(12.0))
                                                                    .color(theme::text_primary()),
                                                                );
                                                                if !f.label.is_empty() && f.label != f.key {
                                                                    ui.label(
                                                                        RichText::new(&f.key)
                                                                            .font(theme::font_mono(10.5))
                                                                            .color(theme::text_muted()),
                                                                    );
                                                                }
                                                                if running && !f.hot_reload {
                                                                    widgets::pill_badge(
                                                                        ui,
                                                                        "Restart Only",
                                                                        BadgeTone::Gold,
                                                                    );
                                                                }
                                                            });
                                                            if !f.description.is_empty() {
                                                                ui.label(
                                                                    RichText::new(&f.description)
                                                                        .font(theme::font_body(11.0))
                                                                        .color(theme::text_muted()),
                                                                );
                                                            }
                                                        });

                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                if let Some(ref opts) = f.options {
                                                                    if !opts.is_empty() {
                                                                        ui.add_enabled_ui(!key_locked, |ui| {
                                                                            ComboBox::from_id_salt(
                                                                                format!("cfg_opt_{map_key}"),
                                                                            )
                                                                            .width(160.0)
                                                                            .selected_text(draft_val.as_str())
                                                                            .show_ui(ui, |ui| {
                                                                                for o in opts {
                                                                                    ui.selectable_value(
                                                                                        draft_val,
                                                                                        o.clone(),
                                                                                        o,
                                                                                    );
                                                                                }
                                                                            });
                                                                        });
                                                                        return;
                                                                    }
                                                                }
                                                                if f.kind == "bool"
                                                                    || matches!(
                                                                        f.value
                                                                            .to_ascii_lowercase()
                                                                            .as_str(),
                                                                        "true" | "false" | "on" | "off"
                                                                    )
                                                                {
                                                                    let is_on_off = matches!(
                                                                        f.value
                                                                            .to_ascii_lowercase()
                                                                            .as_str(),
                                                                        "on" | "off"
                                                                    );
                                                                    let opts = if is_on_off {
                                                                        ["on", "off"]
                                                                    } else {
                                                                        ["true", "false"]
                                                                    };
                                                                    ui.add_enabled_ui(!key_locked, |ui| {
                                                                        ComboBox::from_id_salt(
                                                                            format!("cfg_bool_{map_key}"),
                                                                        )
                                                                        .width(110.0)
                                                                        .selected_text(draft_val.as_str())
                                                                        .show_ui(ui, |ui| {
                                                                            for o in opts {
                                                                                ui.selectable_value(
                                                                                    draft_val,
                                                                                    o.to_string(),
                                                                                    o,
                                                                                );
                                                                            }
                                                                        });
                                                                    });
                                                                } else {
                                                                    ui.add_enabled(
                                                                        !key_locked,
                                                                        TextEdit::singleline(draft_val)
                                                                            .font(theme::font_mono(12.0))
                                                                            .desired_width(170.0),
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
                                ConfigViewMode::Raw => {
                                    ui.add_enabled(
                                        !locked && !ed.saving,
                                        TextEdit::multiline(&mut ed.draft_raw)
                                            .font(theme::font_mono(12.0))
                                            .desired_width(f32::INFINITY)
                                            .desired_rows(18),
                                    );
                                }
                                ConfigViewMode::Diff => {
                                    let diff_lines = compute_config_diff(&ed);
                                    if diff_lines.is_empty() {
                                        widgets::empty_state(
                                            ui,
                                            "No Unsaved Edits",
                                            "Modify fields or raw text to preview exact changes before saving.",
                                            None,
                                        );
                                    } else {
                                        Frame::new()
                                            .fill(theme::bg_input())
                                            .stroke(Stroke::new(1.0, theme::border_subtle()))
                                            .corner_radius(CornerRadius::same(8))
                                            .inner_margin(Margin::same(10))
                                            .show(ui, |ui| {
                                                for line in &diff_lines {
                                                    let col = if line.starts_with('+') {
                                                        theme::accent_mint()
                                                    } else if line.starts_with('-') {
                                                        theme::accent_crimson()
                                                    } else {
                                                        theme::text_secondary()
                                                    };
                                                    ui.label(
                                                        RichText::new(line)
                                                            .font(theme::font_mono(11.5))
                                                            .color(col),
                                                    );
                                                }
                                            });
                                    }
                                }
                            }
                        }
                    });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                let has_dirty = !compute_config_diff(&ed).is_empty();
                ui.horizontal(|ui| {
                    if widgets::ghost_button(ui, "Reveal File").clicked() {
                        state.rpc.call(
                            "mods:reveal",
                            "app:reveal_in_explorer",
                            json!({ "path": ed.selected_path }),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can_save = !locked && !ed.saving && !ed.loading && has_dirty;
                        if widgets::gradient_cta_button(
                            ui,
                            if ed.saving { "Saving..." } else { "Save Config" },
                            None,
                            Vec2::new(130.0, 30.0),
                            can_save,
                        )
                        .clicked()
                        {
                            request_save = true;
                        }
                        if widgets::ghost_button(ui, "Close").clicked() {
                            close_modal = true;
                        }
                    });
                });
            });

        if let Some(new_path) = switch_to_path {
            ed.selected_path = new_path.clone();
            ed.loading = true;
            ed.error = None;
            ed.allow_live_reload = false;
            state.rpc.call(
                "mods:get_mod_config",
                "mods:get_mod_config",
                json!({ "mod_id": ed.mod_id, "path": new_path }),
            );
        }

        if request_save {
            ed.saving = true;
            let live_flag = running && ed.hot_reload && !ed.game_closed_only && ed.allow_live_reload;
            let payload = if ed.mode == ConfigViewMode::Raw {
                json!({
                    "mod_id": ed.mod_id,
                    "path": ed.selected_path,
                    "raw_text": ed.draft_raw,
                    "allow_live_reload": live_flag,
                })
            } else {
                let mut updates = Vec::new();
                for f in &ed.fields {
                    let k = format!("{}::{}", f.section.as_deref().unwrap_or(""), f.key);
                    if let Some(cur) = ed.field_drafts.get(&k) {
                        if cur != &f.value {
                            updates.push(json!({
                                "section": f.section,
                                "key": f.key,
                                "value": cur,
                            }));
                        }
                    }
                }
                json!({
                    "mod_id": ed.mod_id,
                    "path": ed.selected_path,
                    "updates": updates,
                    "allow_live_reload": live_flag,
                })
            };
            state
                .rpc
                .call("mods:save_mod_config", "mods:save_mod_config", payload);
        }

        if jump_controls {
            state.navigate_to_subtab(Route::Controls, "mod_hotkeys");
        }

        if !close_modal {
            self.config_editor = Some(ed);
        }
    }

    fn show_vise_integrity_modal(&mut self, ctx: &egui::Context, state: &mut SharedAppState) {
        if !self.vise_modal.open {
            return;
        }
        paint_backdrop(ctx, "vise_integrity_backdrop");
        let screen = ctx.content_rect();
        let w = (screen.width() - 80.0).clamp(640.0, 800.0);
        let h = (screen.height() - 80.0).clamp(480.0, 640.0);

        let mut close_modal = false;
        let mut want_refresh = false;
        let mut want_edit_vise_ini = false;

        Window::new("VISE Core Integrity Doctor")
            .id(Id::unique("vise_integrity_win"))
            .order(Order::Foreground)
            .fade_in(false)
            .frame(modal_window_frame(ctx))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(w, h))
            .show(ctx, |ui| {
                if self.vise_modal.loading {
                    widgets::loading_spinner_row(
                        ui,
                        "Verifying SHA-256 hashes against bin\\.vise-install-manifest.json...",
                    );
                } else if let Some(ref err) = self.vise_modal.error {
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Crimson,
                        "Manifest Verification Error",
                        err,
                        None,
                    );
                } else if let Some(ref rep) = self.vise_modal.report {
                    let ver = rep.vise_version.as_deref().unwrap_or("0.9.10");
                    let upd = rep
                        .update_available
                        .as_deref()
                        .map(|u| format!(" (Update {u} available)"))
                        .unwrap_or_default();
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Teal,
                        &format!("VISE Core {ver}{upd}"),
                        "Read-only verification against bin\\.vise-install-manifest.json. The launcher NEVER mutates VISE's core install manifest.",
                        None,
                    );
                    ui.add_space(8.0);

                    let issues_cnt = rep.modified_unexpected_count + rep.missing_count;
                    ui.columns(4, |cols| {
                        detail_kv(&mut cols[0], "TRACKED", &rep.total_files.to_string());
                        detail_kv(&mut cols[1], "SHA-256 CLEAN", &rep.ok_count.to_string());
                        detail_kv(
                            &mut cols[2],
                            "DISABLED / PRESERVED",
                            &(rep.disabled_count + rep.modified_preserved_count).to_string(),
                        );
                        detail_kv(&mut cols[3], "MISSING / DIFF", &issues_cnt.to_string());
                    });

                    ui.add_space(8.0);
                    widgets::surface_card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("bin\\vise.ini Quick Health")
                                    .font(theme::font_semibold(12.5))
                                    .color(theme::text_primary()),
                            );
                            widgets::pill_badge(
                                ui,
                                &format!("frame_gen_compat = {}", rep.vise_ini_frame_gen_compat),
                                if rep.vise_ini_frame_gen_compat.eq_ignore_ascii_case("off") {
                                    BadgeTone::Gold
                                } else {
                                    BadgeTone::Mint
                                },
                            );
                            widgets::pill_badge(
                                ui,
                                &format!(
                                    "Luau Scripts: {} / {}",
                                    rep.active_luau_scripts, rep.vise_ini_max_scripts
                                ),
                                BadgeTone::Teal,
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if widgets::secondary_button(ui, "Edit vise.ini").clicked() {
                                    want_edit_vise_ini = true;
                                    close_modal = true;
                                }
                            });
                        });
                    });

                    ui.add_space(8.0);
                    widgets::segmented_control(
                        ui,
                        &mut self.vise_modal.filter,
                        &[
                            (ViseFilter::All, "All"),
                            (ViseFilter::Issues, "Non-Clean / Notes"),
                            (ViseFilter::Disabled, "Disabled"),
                            (ViseFilter::Preserved, "Preserved"),
                        ],
                        true,
                    );
                    ui.add_space(6.0);

                    let filtered: Vec<_> = rep
                        .entries
                        .iter()
                        .filter(|e| match self.vise_modal.filter {
                            ViseFilter::All => true,
                            ViseFilter::Issues => e.status != IntegrityFileStatus::Ok,
                            ViseFilter::Disabled => e.status == IntegrityFileStatus::Disabled,
                            ViseFilter::Preserved => {
                                e.status == IntegrityFileStatus::ModifiedPreserved
                                    || e.preserved_user_file
                            }
                        })
                        .collect();

                    let list_h = (h - 330.0).max(160.0);
                    Frame::new()
                        .fill(theme::bg_input())
                        .stroke(Stroke::new(1.0, theme::border_subtle()))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ScrollArea::vertical()
                                .id_salt("vise_integrity_rows")
                                .max_height(list_h)
                                .show_rows(ui, 22.0, filtered.len(), |ui, range| {
                                    ui.set_min_width(ui.available_width());
                                    for e in &filtered[range] {
                                        let (st_lbl, st_tone) = match e.status {
                                            IntegrityFileStatus::Ok => ("SHA-256 Clean", BadgeTone::Mint),
                                            IntegrityFileStatus::Disabled => ("Disabled (.disabled)", BadgeTone::Muted),
                                            IntegrityFileStatus::ModifiedPreserved => ("User Preserved", BadgeTone::Teal),
                                            IntegrityFileStatus::ModifiedUnexpected => ("Modified (Hash Diff)", BadgeTone::Gold),
                                            IntegrityFileStatus::Missing => ("Missing", BadgeTone::Crimson),
                                        };
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(
                                                    e.actual_path
                                                        .as_deref()
                                                        .unwrap_or(e.rel_path.as_str()),
                                                )
                                                .font(theme::font_mono(11.5))
                                                .color(theme::text_primary()),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    widgets::pill_badge(ui, st_lbl, st_tone);
                                                },
                                            );
                                        });
                                    }
                                });
                        });
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if widgets::secondary_button(ui, "Refresh Verification").clicked() {
                        want_refresh = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::accent_button(ui, "Close", BadgeTone::Pink).clicked() {
                            close_modal = true;
                        }
                    });
                });
            });

        if want_refresh {
            self.open_vise_integrity(state);
        }
        if want_edit_vise_ini {
            self.open_config_editor(
                "vise-core",
                "VISE Core (vise.ini)",
                vec![ModConfigRef {
                    path: "bin/vise.ini".to_string(),
                    label: "vise.ini".to_string(),
                    format: crate::services::mods::registry::ModConfigFormat::Ini,
                    hot_reload: false,
                    has_hotkeys: false,
                }],
                state,
            );
        }
        if close_modal {
            self.vise_modal.open = false;
            self.vise_modal.report = None;
            self.vise_modal.error = None;
        }
    }

    fn show_rollback_modal(&mut self, ctx: &egui::Context, state: &mut SharedAppState) {
        if !self.rollback_modal_open {
            return;
        }
        paint_backdrop(ctx, "mods_rollback_backdrop");
        let running = state.is_game_running();
        let mut close_modal = false;
        let mut rollback_tx_id: Option<String> = None;
        let mut jump_backups = false;

        Window::new("Mod Snapshots & Rollback History")
            .id(Id::unique("mods_rollback_win"))
            .order(Order::Foreground)
            .fade_in(false)
            .frame(modal_window_frame(ctx))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(620.0, 420.0))
            .show(ctx, |ui| {
                widgets::callout_banner(
                    ui,
                    BadgeTone::Teal,
                    &format!("{} Mod Transaction(s) Recorded", self.transactions.len()),
                    "Every mod install, update, or uninstall records an atomic rollback snapshot under .launcher\\snapshots\\<tx_id>\\.",
                    None,
                );
                ui.add_space(8.0);

                ScrollArea::vertical()
                    .id_salt("mods_tx_scroll")
                    .max_height(255.0)
                    .show(ui, |ui| {
                        if self.transactions.is_empty() {
                            widgets::empty_state(
                                ui,
                                "No Mod Transactions Yet",
                                "Install, update, or uninstall a mod through the launcher to create atomic rollback checkpoints.",
                                None,
                            );
                        } else {
                            for tx in &self.transactions {
                                widgets::surface_card(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(&tx.mod_name)
                                                        .font(theme::font_semibold(13.0))
                                                        .color(theme::text_primary()),
                                                );
                                                widgets::pill_badge(
                                                    ui,
                                                    &tx.kind,
                                                    if tx.rolled_back {
                                                        BadgeTone::Muted
                                                    } else {
                                                        BadgeTone::Pink
                                                    },
                                                );
                                                if tx.rolled_back {
                                                    widgets::pill_badge(
                                                        ui,
                                                        "Rolled Back",
                                                        BadgeTone::Muted,
                                                    );
                                                }
                                            });
                                            ui.label(
                                                RichText::new(format!(
                                                    "{}  |  +{} / ~{} / -{}",
                                                    short_timestamp(&tx.created_at_utc),
                                                    tx.created_files.len(),
                                                    tx.overwritten_files.len(),
                                                    tx.removed_files.len()
                                                ))
                                                .font(theme::font_mono(11.0))
                                                .color(theme::text_muted()),
                                            );
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let enabled = !running && !tx.rolled_back;
                                                if ui
                                                    .add_enabled(
                                                        enabled,
                                                        egui::Button::new(
                                                            RichText::new("Rollback")
                                                                .font(theme::font_semibold(12.0))
                                                                .color(theme::accent_gold()),
                                                        )
                                                        .fill(BadgeTone::Gold.fill())
                                                        .stroke(Stroke::new(
                                                            1.0,
                                                            BadgeTone::Gold.border(),
                                                        ))
                                                        .corner_radius(CornerRadius::same(7)),
                                                    )
                                                    .clicked()
                                                {
                                                    rollback_tx_id = Some(tx.tx_id.clone());
                                                }
                                            },
                                        );
                                    });
                                });
                                ui.add_space(5.0);
                            }
                        }
                    });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if widgets::secondary_button(ui, "Open Full Backup Vault").clicked() {
                        jump_backups = true;
                        close_modal = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::accent_button(ui, "Close", BadgeTone::Pink).clicked() {
                            close_modal = true;
                        }
                    });
                });
            });

        if let Some(tx_id) = rollback_tx_id {
            state.rpc.call(
                format!("mods:rollback:{tx_id}"),
                "mods:rollback_tx",
                json!({ "tx_id": tx_id }),
            );
            close_modal = true;
        }
        if jump_backups {
            state.navigate_to_subtab(Route::Diagnostics, "backups");
        }
        if close_modal {
            self.rollback_modal_open = false;
        }
    }

    fn show_general_guide_modal(&mut self, ctx: &egui::Context, state: &mut SharedAppState) {
        if !self.general_guide_modal.open {
            return;
        }
        paint_backdrop(ctx, "mods_general_guide_backdrop");
        let screen = ctx.content_rect();
        let w = (screen.width() - 80.0).clamp(640.0, 820.0);
        let h = (screen.height() - 80.0).clamp(500.0, 660.0);

        let mut close_modal = false;
        let mut jump_to_mod: Option<String> = None;

        Window::new("How to Use Mods — GTA6HUST Mod Manager Guide")
            .id(Id::unique("mods_general_guide_win"))
            .order(Order::Foreground)
            .fade_in(false)
            .frame(modal_window_frame(ctx))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(w, h))
            .show(ctx, |ui| {
                widgets::segmented_control(
                    ui,
                    &mut self.general_guide_modal.tab,
                    &[
                        (GeneralGuideTab::Workflow, "Mod Manager Guide"),
                        (GeneralGuideTab::Hotkeys, "All-Mods Hotkey Cheatsheet"),
                    ],
                    true,
                );
                ui.add_space(8.0);

                let body_h = (h - 125.0).max(240.0);
                if self.general_guide_modal.loading {
                    widgets::loading_spinner_row(ui, "Building live guide & hotkey cheatsheet...");
                } else if let Some(ref err) = self.general_guide_modal.error {
                    widgets::callout_banner(ui, BadgeTone::Crimson, "Guide Load Error", err, None);
                } else if let Some(ref guide) = self.general_guide_modal.guide {
                    match self.general_guide_modal.tab {
                        GeneralGuideTab::Workflow => {
                            ScrollArea::vertical()
                                .id_salt("mods_general_guide_scroll")
                                .max_height(body_h)
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.label(
                                        RichText::new(&guide.subtitle)
                                            .font(theme::font_body(12.5))
                                            .color(theme::text_secondary()),
                                    );
                                    ui.add_space(8.0);
                                    for sec in &guide.sections {
                                        widgets::surface_card(ui, |ui| {
                                            ui.set_min_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(&sec.title)
                                                        .font(theme::font_semibold(13.5))
                                                        .color(theme::text_primary()),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        widgets::pill_badge(
                                                            ui,
                                                            &sec.badge,
                                                            BadgeTone::Teal,
                                                        );
                                                    },
                                                );
                                            });
                                            ui.add_space(3.0);
                                            ui.label(
                                                RichText::new(&sec.summary)
                                                    .font(theme::font_body(12.0))
                                                    .color(theme::text_secondary()),
                                            );
                                            ui.add_space(4.0);
                                            for b in &sec.bullets {
                                                ui.label(
                                                    RichText::new(format!("- {b}"))
                                                        .font(theme::font_body(11.5))
                                                        .color(theme::text_primary()),
                                                );
                                            }
                                        });
                                        ui.add_space(6.0);
                                    }
                                });
                        }
                        GeneralGuideTab::Hotkeys => {
                            ui.horizontal(|ui| {
                                ui.add(
                                    TextEdit::singleline(&mut self.general_guide_modal.search)
                                        .hint_text("Filter hotkeys by mod name, key, or action...")
                                        .desired_width(320.0),
                                );
                                if !self.general_guide_modal.search.is_empty()
                                    && widgets::ghost_button(ui, "Clear").clicked()
                                {
                                    self.general_guide_modal.search.clear();
                                }
                            });
                            ui.add_space(6.0);
                            let q = self.general_guide_modal.search.trim().to_ascii_lowercase();
                            ScrollArea::vertical()
                                .id_salt("mods_hotkeys_cheatsheet_scroll")
                                .max_height((body_h - 36.0).max(200.0))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    let mut shown = 0usize;
                                    for row in &guide.quick_hotkeys {
                                        if !q.is_empty() {
                                            let hit = row.mod_name.to_ascii_lowercase().contains(&q)
                                                || row.action.to_ascii_lowercase().contains(&q)
                                                || row
                                                    .keys
                                                    .iter()
                                                    .any(|k| k.to_ascii_lowercase().contains(&q));
                                            if !hit {
                                                continue;
                                            }
                                        }
                                        shown += 1;
                                        Frame::new()
                                            .fill(theme::bg_surface_2())
                                            .stroke(Stroke::new(1.0, theme::border_subtle()))
                                            .corner_radius(CornerRadius::same(7))
                                            .inner_margin(Margin::symmetric(10, 7))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    paint_keycap_combo(ui, &row.keys);
                                                    ui.add_space(6.0);
                                                    ui.vertical(|ui| {
                                                        ui.horizontal_wrapped(|ui| {
                                                            ui.label(
                                                                RichText::new(&row.mod_name)
                                                                    .font(theme::font_semibold(12.0))
                                                                    .color(theme::text_primary()),
                                                            );
                                                            if !row.enabled {
                                                                widgets::pill_badge(
                                                                    ui,
                                                                    "Disabled",
                                                                    BadgeTone::Muted,
                                                                );
                                                            }
                                                        });
                                                        ui.label(
                                                            RichText::new(&row.action)
                                                                .font(theme::font_body(11.5))
                                                                .color(theme::text_secondary()),
                                                        );
                                                    });
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            if widgets::ghost_button(ui, "Inspect")
                                                                .clicked()
                                                            {
                                                                jump_to_mod =
                                                                    Some(row.mod_id.clone());
                                                                close_modal = true;
                                                            }
                                                        },
                                                    );
                                                });
                                            });
                                        ui.add_space(4.0);
                                    }
                                    if shown == 0 {
                                        widgets::empty_state(
                                            ui,
                                            "No Matching Mod Hotkeys",
                                            "Try clearing your filter or expanding individual mod cards onto their How to Use tab.",
                                            None,
                                        );
                                    }
                                });
                        }
                    }
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Tip: Click 'How to Use' on any mod card for full steps, hotkeys & installed README files.")
                            .font(theme::font_body(11.0))
                            .color(theme::text_muted()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::accent_button(ui, "Close", BadgeTone::Pink).clicked() {
                            close_modal = true;
                        }
                    });
                });
            });

        if let Some(mid) = jump_to_mod {
            self.filter = ModFilter::All;
            self.search.clear();
            self.expanded_ids.insert(mid.clone());
            self.detail_tabs.insert(mid.clone(), DetailTab::HowToUse);
            if !self.details_cache.contains_key(&mid) {
                self.request_details(&mid, state);
            }
        }
        if close_modal {
            self.general_guide_modal.open = false;
            self.general_guide_modal.guide = None;
            self.general_guide_modal.error = None;
            self.general_guide_modal.search.clear();
            self.general_guide_modal.search.shrink_to_fit();
        }
    }

    fn show_update_source_modal(&mut self, ctx: &egui::Context, state: &mut SharedAppState) {
        let Some(mut modal) = self.update_source_modal.take() else {
            return;
        };

        paint_backdrop(ctx, "mods_update_source_backdrop");
        let mut close_modal = false;
        let mut submit_payload: Option<Value> = None;

        Window::new(format!("Set Update Source — {}", modal.mod_name))
            .id(Id::unique("mods_update_source_win"))
            .order(Order::Foreground)
            .fade_in(false)
            .frame(modal_window_frame(ctx))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(590.0, 355.0))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("Choose where the Online Update Checker looks for new releases of this mod (strictly HTTPS, persisted in .launcher\\mods-registry.json).")
                        .font(theme::font_body(12.0))
                        .color(theme::text_secondary()),
                );
                ui.add_space(8.0);

                widgets::segmented_control(
                    ui,
                    &mut modal.mode,
                    &[
                        (UpdateSourceKindChoice::DefaultBuiltin, "Built-In"),
                        (UpdateSourceKindChoice::Github, "GitHub"),
                        (UpdateSourceKindChoice::Gitea, "Forgejo/Gitea"),
                        (UpdateSourceKindChoice::JsonManifest, "JSON URL"),
                        (UpdateSourceKindChoice::Disabled, "Disable"),
                    ],
                    !modal.saving,
                );
                ui.add_space(10.0);

                match modal.mode {
                    UpdateSourceKindChoice::DefaultBuiltin => {
                        widgets::callout_banner(
                            ui,
                            if modal.has_builtin {
                                BadgeTone::Teal
                            } else {
                                BadgeTone::Muted
                            },
                            "Use Built-In Default Source",
                            &format!(
                                "Clears any custom override for this mod. Built-in source: {}",
                                modal.builtin_label
                            ),
                            None,
                        );
                    }
                    UpdateSourceKindChoice::Github => {
                        ui.label(
                            RichText::new("GitHub Repository (`owner/repo` or full GitHub URL)")
                                .font(theme::font_semibold(12.0))
                                .color(theme::text_primary()),
                        );
                        ui.add_space(3.0);
                        ui.add_enabled(
                            !modal.saving,
                            TextEdit::singleline(&mut modal.repo)
                                .font(theme::font_mono(12.0))
                                .hint_text("e.g. letilav0/VISE or 0xAuro/NativeQuit")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(6.0);
                        ui.add_enabled(
                            !modal.saving,
                            egui::Checkbox::new(
                                &mut modal.include_prereleases,
                                RichText::new("Include pre-releases (alpha / beta / rc tags)")
                                    .font(theme::font_body(12.0))
                                    .color(theme::text_secondary()),
                            ),
                        );
                    }
                    UpdateSourceKindChoice::Gitea => {
                        ui.label(
                            RichText::new("Forgejo / Gitea Server Base (HTTPS)")
                                .font(theme::font_semibold(12.0))
                                .color(theme::text_primary()),
                        );
                        ui.add_enabled(
                            !modal.saving,
                            TextEdit::singleline(&mut modal.api_base)
                                .font(theme::font_mono(12.0))
                                .hint_text("https://git.gtahub.st")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Repository (`owner/repo`)")
                                .font(theme::font_semibold(12.0))
                                .color(theme::text_primary()),
                        );
                        ui.add_enabled(
                            !modal.saving,
                            TextEdit::singleline(&mut modal.repo)
                                .font(theme::font_mono(12.0))
                                .hint_text("seven/homestead")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(4.0);
                        ui.add_enabled(
                            !modal.saving,
                            egui::Checkbox::new(
                                &mut modal.include_prereleases,
                                RichText::new("Include pre-releases")
                                    .font(theme::font_body(12.0))
                                    .color(theme::text_secondary()),
                            ),
                        );
                    }
                    UpdateSourceKindChoice::JsonManifest => {
                        ui.label(
                            RichText::new("Custom HTTPS JSON Manifest URL")
                                .font(theme::font_semibold(12.0))
                                .color(theme::text_primary()),
                        );
                        ui.add_space(3.0);
                        ui.add_enabled(
                            !modal.saving,
                            TextEdit::singleline(&mut modal.manifest_url)
                                .font(theme::font_mono(12.0))
                                .hint_text("https://example.com/mod/latest.json")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Expected JSON keys: {\"version\": \"1.2.0\", \"url\": \"https://...\", \"notes\": \"...\"}")
                                .font(theme::font_mono(10.5))
                                .color(theme::text_muted()),
                        );
                    }
                    UpdateSourceKindChoice::Disabled => {
                        widgets::callout_banner(
                            ui,
                            BadgeTone::Gold,
                            "Skip This Mod During Update Checks",
                            "Online update checks will never query any endpoint for this mod even when Online Mod Updates is ON.",
                            None,
                        );
                    }
                }

                if let Some(ref err) = modal.error {
                    ui.add_space(8.0);
                    widgets::callout_banner(ui, BadgeTone::Crimson, "Validation Error", err, None);
                }

                ui.add_space(14.0);
                ui.separator();
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if widgets::ghost_button(ui, "Cancel").clicked() {
                        close_modal = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::gradient_cta_button(
                            ui,
                            if modal.saving { "Saving..." } else { "Save Source" },
                            None,
                            Vec2::new(130.0, 30.0),
                            !modal.saving,
                        )
                        .clicked()
                        {
                            let src_val = match modal.mode {
                                UpdateSourceKindChoice::DefaultBuiltin => Value::Null,
                                UpdateSourceKindChoice::Github => json!({
                                    "kind": "github_release",
                                    "repo": modal.repo.trim(),
                                    "include_prereleases": modal.include_prereleases,
                                }),
                                UpdateSourceKindChoice::Gitea => json!({
                                    "kind": "gitea_release",
                                    "api_base": modal.api_base.trim(),
                                    "repo": modal.repo.trim(),
                                    "include_prereleases": modal.include_prereleases,
                                }),
                                UpdateSourceKindChoice::JsonManifest => json!({
                                    "kind": "json_manifest",
                                    "url": modal.manifest_url.trim(),
                                }),
                                UpdateSourceKindChoice::Disabled => json!({ "kind": "disabled" }),
                            };
                            submit_payload = Some(json!({
                                "mod_id": modal.mod_id,
                                "source": src_val,
                            }));
                        }
                    });
                });
            });

        if let Some(payload) = submit_payload {
            modal.saving = true;
            modal.error = None;
            state
                .rpc
                .call("mods:set_update_source", "mods:set_update_source", payload);
        }

        if !close_modal {
            self.update_source_modal = Some(modal);
        }
    }
}

impl LauncherView for ModsView {
    fn on_enter(&mut self, state: &mut SharedAppState) {
        self.consume_pending_drops(state);
        if !self.loaded_once || !self.loading {
            self.request_list(false, state);
        }
    }

    fn on_event(&mut self, event: &str, payload: &Value, state: &mut SharedAppState) {
        if event == "download_progress" {
            if let Ok(ev) = serde_json::from_value::<DownloadProgressEvent>(payload.clone()) {
                if ev.kind == DownloadKind::Mod {
                    if ev.done {
                        if ev.ok {
                            if let Some(staged_path) = ev
                                .result
                                .as_ref()
                                .and_then(|r| r.get("staged_file_path"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string())
                            {
                                let verified_tag = if ev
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
                                    "Mod Update Ready to Stage",
                                    format!(
                                        "Downloaded {}{verified_tag} — opening collision preview & rollback modal.",
                                        ev.label
                                    ),
                                );
                                self.install_modal.open_for_paths(vec![staged_path], state);
                            }
                        } else if ev.cancelled {
                            state.push_toast(
                                BadgeTone::Gold,
                                "Mod Download Cancelled",
                                format!("Cancelled {} and deleted partial files.", ev.label),
                            );
                        } else if let Some(ref err) = ev.error {
                            state.push_toast(
                                BadgeTone::Crimson,
                                "Mod Update Download Failed",
                                err.clone(),
                            );
                        }
                        self.active_mod_download = None;
                    } else {
                        self.active_mod_download = Some(ev);
                    }
                }
            }
        }
    }

    fn on_leave(&mut self, _state: &mut SharedAppState) {
        self.details_cache.clear();
        if !self.vise_modal.open {
            self.vise_modal.report = None;
            self.vise_modal.error = None;
        }
        if !self.general_guide_modal.open {
            self.general_guide_modal.guide = None;
            self.general_guide_modal.error = None;
            self.general_guide_modal.search.clear();
            self.general_guide_modal.search.shrink_to_fit();
        }
        self.install_modal.release_transient_buffers();
    }

    fn on_rpc_response(&mut self, msg: &RpcResponseMsg, state: &mut SharedAppState) -> bool {
        if !msg.tag.starts_with("mods:") {
            return false;
        }

        if let Some(outcome) = self.install_modal.handle_rpc(msg, state) {
            if let InstallOutcome::Committed { tx_id, mod_name } = outcome {
                if !tx_id.is_empty() {
                    self.recent_rollback_banner = Some((tx_id, mod_name));
                }
                self.details_cache.clear();
                self.request_list(true, state);
                state.refresh_global_state();
            }
            return true;
        }

        match msg.tag.as_str() {
            "mods:list" | "mods:rescan" => {
                let is_rescan = msg.tag == "mods:rescan";
                match &msg.result {
                    Ok(val) => self.apply_list_payload(val, is_rescan, state),
                    Err(e) => {
                        self.loading = false;
                        self.load_error = Some(e.message.clone());
                        if state.active_route == Route::Mods {
                            state.view_ready_for_screenshot = true;
                        }
                    }
                }
                true
            }
            "mods:pick_file" => {
                if let Ok(val) = &msg.result {
                    let paths: Vec<String> = val
                        .get("paths")
                        .and_then(|v| v.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default();
                    if !paths.is_empty() {
                        self.install_modal.open_for_paths(paths, state);
                    }
                }
                true
            }
            "mods:pick_folder" => {
                if let Ok(val) = &msg.result {
                    if let Some(p) = val.get("path").and_then(|v| v.as_str()) {
                        if !p.is_empty() {
                            self.install_modal.open_for_paths(vec![p.to_string()], state);
                        }
                    }
                }
                true
            }
            "mods:get_vise_integrity" => {
                self.vise_modal.loading = false;
                match &msg.result {
                    Ok(val) => match serde_json::from_value::<ViseIntegrityReport>(val.clone()) {
                        Ok(rep) => {
                            self.vise_modal.report = Some(rep);
                            self.vise_modal.error = None;
                        }
                        Err(e) => {
                            self.vise_modal.error =
                                Some(format!("Failed to decode integrity report: {e}"));
                        }
                    },
                    Err(e) => {
                        self.vise_modal.error = Some(e.message.clone());
                    }
                }
                true
            }
            "mods:get_mod_config" => {
                if let Some(ref mut ed) = self.config_editor {
                    ed.loading = false;
                    match &msg.result {
                        Ok(val) => {
                            ed.error = None;
                            ed.hot_reload = val
                                .get("hot_reload")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(ed.hot_reload);
                            ed.game_closed_only = val
                                .get("game_closed_only")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(ed.game_closed_only);
                            ed.has_hotkeys = val
                                .get("has_hotkeys")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(ed.has_hotkeys);
                            ed.fg_compat_warning = val
                                .get("fg_compat_warning")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string());
                            ed.ultrawide_conflict_warning = val
                                .get("ultrawide_conflict_warning")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string());
                            ed.original_raw = val
                                .get("raw")
                                .or_else(|| val.get("raw_text"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            ed.draft_raw = ed.original_raw.clone();
                            ed.fields = val
                                .get("fields")
                                .or_else(|| val.get("entries"))
                                .and_then(|v| {
                                    serde_json::from_value::<Vec<ConfigFieldSchema>>(v.clone()).ok()
                                })
                                .unwrap_or_default();
                            ed.field_drafts.clear();
                            for f in &ed.fields {
                                let k =
                                    format!("{}::{}", f.section.as_deref().unwrap_or(""), f.key);
                                ed.field_drafts.insert(k, f.value.clone());
                            }
                        }
                        Err(e) => {
                            ed.error = Some(e.message.clone());
                        }
                    }
                }
                true
            }
            "mods:save_mod_config" => {
                if let Some(ref mut ed) = self.config_editor {
                    ed.saving = false;
                    match &msg.result {
                        Ok(_) => {
                            state.push_toast(
                                BadgeTone::Mint,
                                "Mod Config Saved",
                                format!("{} backed up & written atomically.", ed.selected_path),
                            );
                            let mid = ed.mod_id.clone();
                            let path = ed.selected_path.clone();
                            ed.loading = true;
                            state.rpc.call(
                                "mods:get_mod_config",
                                "mods:get_mod_config",
                                json!({ "mod_id": mid, "path": path }),
                            );
                            state.refresh_global_state();
                        }
                        Err(e) => {
                            state.push_toast(BadgeTone::Crimson, "Save Failed", e.message.clone());
                        }
                    }
                }
                true
            }
            "mods:switch_kbm_hustler" => {
                match &msg.result {
                    Ok(_) => state.push_toast(
                        BadgeTone::Mint,
                        "Built-In KBM Enabled",
                        "Updated bindings.ini (Enabled = 1) so keyboard & mouse keep working.",
                    ),
                    Err(e) => state.push_toast(
                        BadgeTone::Gold,
                        "KBM Switch Reminder",
                        format!("Enable Built-In KBM in Controls Lab ({})", e.message),
                    ),
                }
                true
            }
            "mods:reveal" => {
                if let Err(e) = &msg.result {
                    state.push_toast(BadgeTone::Crimson, "Explorer Error", e.message.clone());
                }
                true
            }
            "mods:open_doc" => {
                if let Err(e) = &msg.result {
                    state.push_toast(BadgeTone::Crimson, "Open Document Error", e.message.clone());
                }
                true
            }
            "mods:open_release_url" => {
                if let Err(e) = &msg.result {
                    state.push_toast(BadgeTone::Crimson, "Open URL Error", e.message.clone());
                }
                true
            }
            "mods:download_update" => {
                match &msg.result {
                    Ok(val) => {
                        let lbl = val
                            .get("label")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Mod update")
                            .to_string();
                        state.push_toast(
                            BadgeTone::Teal,
                            "Downloading Mod Update",
                            format!("Streaming {lbl} via hardened multi-threaded WinHTTP..."),
                        );
                    }
                    Err(e) => {
                        let tone = if e.code == crate::ipc::protocol::ErrorCode::Locked {
                            BadgeTone::Gold
                        } else {
                            BadgeTone::Crimson
                        };
                        state.push_toast(tone, "Mod Download Blocked", e.message.clone());
                    }
                }
                true
            }
            "mods:cancel_download" => {
                if let Err(e) = &msg.result {
                    state.push_toast(BadgeTone::Gold, "Cancel Notice", e.message.clone());
                }
                true
            }
            "mods:set_online_updates_enabled" => {
                self.toggling_online_updates = false;
                match &msg.result {
                    Ok(val) => {
                        let en = val.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                        self.online_updates_enabled = en;
                        state.push_toast(
                            if en { BadgeTone::Mint } else { BadgeTone::Gold },
                            if en {
                                "Online Mod Updates ON"
                            } else {
                                "Online Mod Updates OFF"
                            },
                            if en {
                                "Enabled HTTPS release checking for configured mods."
                            } else {
                                "Mod Manager is now 100% offline — zero outbound update requests."
                            },
                        );
                        self.details_cache.clear();
                        self.request_list(false, state);
                    }
                    Err(e) => {
                        state.push_toast(
                            BadgeTone::Crimson,
                            "Update Setting Failed",
                            e.message.clone(),
                        );
                    }
                }
                true
            }
            "mods:check_updates" => {
                self.checking_updates = false;
                match &msg.result {
                    Ok(val) => {
                        if val.get("skipped").and_then(|v| v.as_bool()) == Some(true) {
                            let reason = val
                                .get("reason")
                                .and_then(|v| v.as_str())
                                .unwrap_or("Online update checks are turned OFF.");
                            state.push_toast(BadgeTone::Gold, "Update Check Skipped", reason);
                        } else {
                            let checked = val
                                .get("checked_count")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0);
                            let found = val
                                .get("updates_found")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0);
                            let errs = val
                                .get("errors_count")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0);
                            let tone = if found > 0 {
                                BadgeTone::Gold
                            } else if errs > 0 {
                                BadgeTone::Coral
                            } else {
                                BadgeTone::Mint
                            };
                            state.push_toast(
                                tone,
                                "Mod Update Check Complete",
                                format!(
                                    "Checked {checked} source(s): {found} update(s) available, {errs} error(s)."
                                ),
                            );
                            self.details_cache.clear();
                            self.request_list(false, state);
                        }
                    }
                    Err(e) => {
                        state.push_toast(
                            BadgeTone::Crimson,
                            "Update Check Failed",
                            e.message.clone(),
                        );
                    }
                }
                true
            }
            "mods:set_update_source" => {
                match &msg.result {
                    Ok(val) => {
                        let mid = val
                            .get("mod_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("mod")
                            .to_string();
                        self.update_source_modal = None;
                        self.details_cache.remove(&mid);
                        state.push_toast(
                            BadgeTone::Mint,
                            "Update Source Saved",
                            format!("Saved update feed preference for {mid}."),
                        );
                        self.request_list(false, state);
                    }
                    Err(e) => {
                        if let Some(ref mut m) = self.update_source_modal {
                            m.saving = false;
                            m.error = Some(e.message.clone());
                        } else {
                            state.push_toast(
                                BadgeTone::Crimson,
                                "Update Source Failed",
                                e.message.clone(),
                            );
                        }
                    }
                }
                true
            }
            "mods:get_usage_guide:general" => {
                self.general_guide_modal.loading = false;
                match &msg.result {
                    Ok(val) => match serde_json::from_value::<ModManagerUsageGuide>(val.clone()) {
                        Ok(g) => {
                            self.general_guide_modal.guide = Some(g);
                            self.general_guide_modal.error = None;
                        }
                        Err(e) => {
                            self.general_guide_modal.error =
                                Some(format!("Failed to decode usage guide: {e}"));
                        }
                    },
                    Err(e) => {
                        self.general_guide_modal.error = Some(e.message.clone());
                    }
                }
                true
            }
            tag if tag.starts_with("mods:details:") => {
                let mod_id = tag.trim_start_matches("mods:details:").to_string();
                if let Ok(val) = &msg.result {
                    let rt: RuntimeHealth = val
                        .get("runtime_health")
                        .or_else(|| val.get("health"))
                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                        .unwrap_or_default();
                    let deps: Vec<String> = val
                        .get("enabled_dependents")
                        .or_else(|| val.get("dependents"))
                        .and_then(|v| v.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default();
                    let files: Vec<DetailedFileItem> = val
                        .get("files")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .map(|f| DetailedFileItem {
                                    display_path: f
                                        .get("display_path")
                                        .or_else(|| f.get("rel_path"))
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string(),
                                    rel_path: f
                                        .get("rel_path")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string(),
                                    root: f
                                        .get("root")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("bin")
                                        .to_string(),
                                    role: f
                                        .get("role")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("file")
                                        .to_string(),
                                    toggle_mode: f
                                        .get("toggle_mode")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("dot_disabled")
                                        .to_string(),
                                    preserve_on_uninstall: f
                                        .get("preserve_on_uninstall")
                                        .and_then(|v| v.as_bool())
                                        .unwrap_or(false),
                                    disabled_rel_path: f
                                        .get("disabled_rel_path")
                                        .and_then(|v| v.as_str())
                                        .map(|s| s.to_string()),
                                    size_bytes: f
                                        .get("size_bytes")
                                        .and_then(|v| v.as_u64())
                                        .unwrap_or(0),
                                    integrity: f
                                        .get("integrity")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("unverified")
                                        .to_string(),
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let usage_guide: Option<ModUsageGuide> = val
                        .get("usage_guide")
                        .and_then(|v| serde_json::from_value(v.clone()).ok());
                    let effective_update_source: Option<EffectiveUpdateSource> = val
                        .get("effective_update_source")
                        .and_then(|v| serde_json::from_value(v.clone()).ok());
                    let online_update: Option<ModUpdateCheckEntry> = val
                        .get("online_update")
                        .filter(|v| !v.is_null())
                        .and_then(|v| serde_json::from_value(v.clone()).ok());
                    self.details_cache.insert(
                        mod_id.clone(),
                        ModDetailsCacheEntry {
                            files,
                            enabled_dependents: deps,
                            runtime_health: rt,
                            usage_guide,
                            effective_update_source,
                            online_update,
                        },
                    );
                    if self.screenshot_guide_mod_id.as_deref() == Some(mod_id.as_str()) {
                        self.screenshot_guide_mod_id = None;
                        state.view_ready_for_screenshot = true;
                    }
                } else if self.screenshot_guide_mod_id.as_deref() == Some(mod_id.as_str()) {
                    self.screenshot_guide_mod_id = None;
                    state.view_ready_for_screenshot = true;
                }
                true
            }
            tag if tag.starts_with("mods:toggle:") => {
                self.busy_mod_id = None;
                match &msg.result {
                    Ok(val) => {
                        if val.get("requires_confirmation").and_then(|v| v.as_bool()) == Some(true)
                        {
                            let mid = val
                                .get("mod_id")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            let dname = self
                                .mods
                                .iter()
                                .find(|m| m.record.id == mid)
                                .map(|m| m.record.display_name.clone())
                                .unwrap_or_else(|| mid.clone());
                            let deps = val
                                .get("dependent_mods")
                                .and_then(|v| v.as_array())
                                .map(|a| {
                                    a.iter()
                                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                        .collect()
                                })
                                .unwrap_or_default();
                            let message = val
                                .get("message")
                                .and_then(|v| v.as_str())
                                .unwrap_or("Enabled mods depend on this item. Disable anyway?")
                                .to_string();
                            self.reverse_deps_prompt = Some(ReverseDepsPrompt {
                                mod_id: mid,
                                display_name: dname,
                                dependent_mods: deps,
                                message,
                            });
                            return true;
                        }

                        let enabled_now = val.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                        let mid = val
                            .get("mod_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();

                        if self.pending_switch_kbm_hustler && !enabled_now {
                            self.pending_switch_kbm_hustler = false;
                            state.rpc.call(
                                "mods:switch_kbm_hustler",
                                "controls:switch_kbm_engine",
                                json!({ "target": "hustler" }),
                            );
                        } else {
                            self.pending_switch_kbm_hustler = false;
                        }

                        if enabled_now {
                            let loaders = val
                                .get("inactive_loader_warnings")
                                .or_else(|| val.get("inactive_loaders"))
                                .and_then(|v| v.as_array());
                            if let Some(first) = loaders.and_then(|a| a.first()) {
                                let lid = first
                                    .get("loader_id")
                                    .or_else(|| first.get("mod_id"))
                                    .or_else(|| first.get("name"))
                                    .and_then(|v| v.as_str())
                                    .or_else(|| first.as_str())
                                    .unwrap_or("vise-vfs")
                                    .to_string();
                                let reason = first
                                    .get("reason")
                                    .or_else(|| first.get("message"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("Required VISE loader is currently disabled.")
                                    .to_string();
                                self.inactive_loader_banner = Some(InactiveLoaderBanner {
                                    loader_id: lid,
                                    reason,
                                });
                            }
                        }

                        state.push_toast(
                            BadgeTone::Mint,
                            if enabled_now { "Mod Enabled" } else { "Mod Disabled" },
                            format!("{mid} updated non-destructively."),
                        );
                        self.details_cache.remove(&mid);
                        self.request_list(false, state);
                        state.refresh_global_state();
                    }
                    Err(e) => {
                        self.pending_switch_kbm_hustler = false;
                        state.push_toast(BadgeTone::Crimson, "Toggle Failed", e.message.clone());
                    }
                }
                true
            }
            tag if tag.starts_with("mods:uninstall:") => {
                self.busy_mod_id = None;
                match &msg.result {
                    Ok(val) => {
                        let tx_id = val
                            .get("tx_id")
                            .or_else(|| val.get("snapshot_id"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let mid = tag.trim_start_matches("mods:uninstall:").to_string();
                        if !tx_id.is_empty() {
                            self.recent_rollback_banner = Some((tx_id, mid.clone()));
                        }
                        state.push_toast(
                            BadgeTone::Mint,
                            "Mod Uninstalled",
                            format!("{mid} removed cleanly."),
                        );
                        self.details_cache.clear();
                        self.request_list(true, state);
                        state.refresh_global_state();
                    }
                    Err(e) => {
                        state.push_toast(BadgeTone::Crimson, "Uninstall Failed", e.message.clone());
                    }
                }
                true
            }
            tag if tag.starts_with("mods:rollback:") => {
                match &msg.result {
                    Ok(_) => {
                        self.recent_rollback_banner = None;
                        state.push_toast(
                            BadgeTone::Teal,
                            "Transaction Rolled Back",
                            "Snapshot restored cleanly.",
                        );
                        self.details_cache.clear();
                        self.request_list(true, state);
                        state.refresh_global_state();
                    }
                    Err(e) => {
                        state.push_toast(BadgeTone::Crimson, "Rollback Failed", e.message.clone());
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut SharedAppState) {
        self.consume_pending_drops(state);

        let running = state.is_game_running();

        // Top View Header & Toolbar
        let top_avail = ui.available_width();
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new((top_avail - 550.0).max(240.0), 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    widgets::section_header(
                        ui,
                        "Mod Manager & Installer",
                        Some(
                            "Unified 6-layer tracker across Hustler native DLLs, VISE plugins, Luau scripts, packages, and bundles.",
                        ),
                    );
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !self.loading,
                        egui::Button::new(
                            RichText::new("Rescan Disk")
                                .font(theme::font_body(12.5))
                                .color(theme::text_secondary()),
                        )
                        .fill(Color32::TRANSPARENT),
                    )
                    .clicked()
                {
                    self.request_list(true, state);
                }
                if widgets::secondary_button(ui, "Snapshots & Rollback").clicked() {
                    self.rollback_modal_open = true;
                }
                if widgets::accent_button(ui, "VISE Core Integrity", BadgeTone::Teal).clicked() {
                    self.open_vise_integrity(state);
                }
                if widgets::gradient_cta_button(
                    ui,
                    "+ Install Mod",
                    None,
                    Vec2::new(124.0, 30.0),
                    !running,
                )
                .clicked()
                {
                    self.trigger_file_picker(state);
                }
            });
        });

        ui.add_space(10.0);

        // 1-Click Recent Transaction Rollback Banner
        if let Some((tx_id, mod_name)) = self.recent_rollback_banner.clone() {
            if widgets::callout_banner(
                ui,
                BadgeTone::Mint,
                &format!("Transaction Completed - {mod_name}"),
                "An atomic rollback snapshot was saved in .launcher\\snapshots\\. You can revert this operation in one click.",
                if running { None } else { Some("Rollback Transaction") },
            ) {
                state.rpc.call(
                    format!("mods:rollback:{tx_id}"),
                    "mods:rollback_tx",
                    json!({ "tx_id": tx_id }),
                );
            }
            ui.add_space(8.0);
        }

        // 1-Click Inactive Loader Enable Banner
        if let Some(banner) = self.inactive_loader_banner.clone() {
            if widgets::callout_banner(
                ui,
                BadgeTone::Gold,
                &format!("Required Loader Disabled ({})", banner.loader_id),
                &banner.reason,
                if running {
                    None
                } else {
                    Some("Enable Loader Now")
                },
            ) {
                self.inactive_loader_banner = None;
                self.dispatch_toggle(&banner.loader_id, true, false, state);
            }
            ui.add_space(8.0);
        }

        // 5-Tile Telemetry Summary Strip
        self.render_telemetry_strip(ui);
        ui.add_space(8.0);

        // Online Mod Updates (Toggleable ON/OFF) & General How-to-Use Strip
        self.render_updates_and_guide_bar(ui, state);
        ui.add_space(8.0);

        // Active Mod Update Download Progress Strip (75ms push events -> opens ModInstallModal)
        if let Some(prog) = self.active_mod_download.clone() {
            let mut want_cancel = false;
            Frame::new()
                .fill(theme::bg_surface_2())
                .stroke(Stroke::new(1.1, BadgeTone::Teal.border()))
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(14, 9))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        widgets::pill_badge(
                            ui,
                            match prog.stage.as_str() {
                                "probing" => "Probing HTTPS",
                                "verifying" => "Verifying SHA-256",
                                _ => "Downloading Update",
                            },
                            BadgeTone::Teal,
                        );
                        ui.label(
                            RichText::new(&prog.label)
                                .font(theme::font_semibold(12.2))
                                .color(theme::text_primary()),
                        );
                        if prog.active_threads > 0 {
                            widgets::pill_badge(
                                ui,
                                &format!("{} threads", prog.active_threads),
                                BadgeTone::Violet,
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::danger_button(ui, "Cancel").clicked() {
                                want_cancel = true;
                            }
                            let speed = if prog.speed_bps > 0 {
                                format!(" · {}/s", format_bytes(prog.speed_bps))
                            } else {
                                String::new()
                            };
                            let sz = if prog.total_bytes > 0 {
                                format!(
                                    "{} / {}{speed}",
                                    format_bytes(prog.bytes_downloaded),
                                    format_bytes(prog.total_bytes)
                                )
                            } else {
                                format!("{}{speed}", format_bytes(prog.bytes_downloaded))
                            };
                            ui.label(
                                RichText::new(sz)
                                    .font(theme::font_mono(11.0))
                                    .color(theme::text_secondary()),
                            );
                        });
                    });
                    ui.add_space(5.0);
                    let frac = (prog.percent / 100.0).clamp(0.0, 1.0);
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(ui.available_width(), 5.0), Sense::hover());
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(3), theme::bg_surface_3());
                    ui.painter().rect_filled(
                        Rect::from_min_size(rect.min, Vec2::new((rect.width() * frac).max(3.0), rect.height())),
                        CornerRadius::same(3),
                        theme::accent_teal(),
                    );
                });
            if want_cancel {
                state.rpc.call(
                    "mods:cancel_download",
                    "mods:cancel_download",
                    json!({ "download_id": prog.download_id }),
                );
            }
            ui.add_space(8.0);
        }

        // Drag-and-Drop Bar
        self.render_dropzone_bar(ui, state);
        ui.add_space(10.0);

        // Filter Pills + Search + Sort
        self.render_filter_toolbar(ui);
        ui.add_space(10.0);

        // Mod List Area
        if self.loading && !self.loaded_once {
            widgets::loading_spinner_row(ui, "Scanning 6 mod layers & parsing runtime logs...");
        } else if let Some(ref err) = self.load_error.clone() {
            if widgets::callout_banner(
                ui,
                BadgeTone::Gold,
                "Mod Discovery Notice",
                err,
                Some("Retry Scan"),
            ) {
                self.request_list(false, state);
            }
        } else {
            let indices = self.filtered_indices();
            if indices.is_empty() {
                if self.mods.is_empty() {
                    if widgets::empty_state(
                        ui,
                        "No Mods Indexed Yet",
                        "Drop a .vmod, .zip, .7z, .dll, .asi, or .luau file anywhere on this window to stage and install safely.",
                        if running { None } else { Some("Install Mod") },
                    ) {
                        self.trigger_file_picker(state);
                    }
                } else if widgets::empty_state(
                    ui,
                    "No Mods Match Your Filter",
                    "Try clearing your search query or switching filter pills.",
                    Some("Clear Filters"),
                ) {
                    self.filter = ModFilter::All;
                    self.search.clear();
                }
            } else {
                for idx in indices {
                    self.render_mod_card(ui, idx, state);
                    ui.add_space(8.0);
                }
            }
        }

        // Overlay Modals
        let ctx = ui.ctx().clone();
        self.install_modal.show(&ctx, state);
        self.show_guardrail_modals(&ctx, state);
        self.show_config_editor_modal(&ctx, state);
        self.show_vise_integrity_modal(&ctx, state);
        self.show_rollback_modal(&ctx, state);
        self.show_general_guide_modal(&ctx, state);
        self.show_update_source_modal(&ctx, state);
    }
}

// ── Pure Helper Functions ───────────────────────────────────────────────────

fn paint_backdrop(ctx: &egui::Context, id_str: &str) {
    let screen = ctx.content_rect();
    Area::new(Id::unique(id_str))
        .order(Order::Middle)
        .fade_in(false)
        .fixed_pos(Pos2::ZERO)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(
                rect,
                CornerRadius::ZERO,
                Color32::from_black_alpha(crate::native_ui::accessibility::modal_scrim_alpha()),
            );
        });
}

fn modal_window_frame(_ctx: &egui::Context) -> Frame {
    Frame::new()
        .fill(theme::bg_surface_1())
        .stroke(Stroke::new(1.0, theme::border_strong()))
        .corner_radius(CornerRadius::same(theme::RADIUS_LG))
        .inner_margin(Margin::same(16))
        .shadow(egui::Shadow {
            offset: [0, 12],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(150),
        })
}

fn stat_tile(
    ui: &mut Ui,
    label: &str,
    value: &str,
    pill: &str,
    pill_tone: BadgeTone,
    sub: &str,
    progress: Option<(f32, Color32)>,
) {
    widgets::surface_card(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.set_min_height(70.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(
            RichText::new(label)
                .font(theme::font_semibold(10.0))
                .color(theme::text_muted()),
        );
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(value)
                    .font(theme::font_display(18.5))
                    .color(theme::text_primary()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                widgets::pill_badge(ui, pill, pill_tone);
            });
        });
        if let Some((frac, col)) = progress {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 5.0), Sense::hover());
            ui.painter()
                .rect_filled(rect, CornerRadius::same(3), theme::bg_surface_3());
            let fill_w = (rect.width() * frac.clamp(0.0, 1.0)).max(2.0);
            let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
            ui.painter()
                .rect_filled(fill_rect, CornerRadius::same(3), col);
        }
        ui.label(
            RichText::new(sub)
                .font(theme::font_mono(10.5))
                .color(theme::text_muted()),
        );
    });
}

fn detail_kv(ui: &mut Ui, key: &str, value: &str) {
    Frame::new()
        .fill(theme::bg_surface_2())
        .stroke(Stroke::new(1.0, theme::border_subtle()))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(9, 7))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new(key)
                    .font(theme::font_semibold(10.0))
                    .color(theme::text_muted()),
            );
            ui.label(
                RichText::new(value)
                    .font(theme::font_mono(11.5))
                    .color(theme::text_primary()),
            );
        });
}

fn matches_filter(m: &ModItemView, flt: ModFilter) -> bool {
    match flt {
        ModFilter::All => true,
        ModFilter::Bundles => m.record.loader_kind == LoaderKind::MultiLayerBundle,
        ModFilter::HustlerNative => m.record.loader_kind == LoaderKind::HustlerNative,
        ModFilter::VisePlugin => m.record.loader_kind == LoaderKind::VisePlugin,
        ModFilter::ViseLuau => m.record.loader_kind == LoaderKind::ViseLuau,
        ModFilter::VisePackage => {
            m.record.loader_kind == LoaderKind::VisePackage || m.record.origin == ModOrigin::Vmod
        }
        ModFilter::Disabled => !m.record.enabled,
        ModFilter::Attention => {
            matches!(
                m.runtime_health.status,
                RuntimeStatusKind::Warning | RuntimeStatusKind::Failed
            ) || m.runtime_health.update_available.is_some()
                || m.online_update
                    .as_ref()
                    .is_some_and(|u| u.status == UpdateCheckStatus::UpdateAvailable)
        }
    }
}

fn health_sort_rank(m: &ModItemView) -> u8 {
    let has_online_upd = m
        .online_update
        .as_ref()
        .is_some_and(|u| u.status == UpdateCheckStatus::UpdateAvailable);
    match m.runtime_health.status {
        RuntimeStatusKind::Failed => 0,
        RuntimeStatusKind::Warning => 1,
        _ if m.runtime_health.update_available.is_some() || has_online_upd => 2,
        _ if m.record.loader_kind == LoaderKind::MultiLayerBundle => 3,
        _ if m.record.enabled => 4,
        _ => 5,
    }
}

fn health_badge(record: &ModRecord, rt: &RuntimeHealth) -> (&'static str, BadgeTone) {
    if !record.enabled || rt.status == RuntimeStatusKind::Disabled {
        return ("Disabled", BadgeTone::Muted);
    }
    match rt.status {
        RuntimeStatusKind::Loaded => ("Loaded", BadgeTone::Mint),
        RuntimeStatusKind::Standby => ("Standby", BadgeTone::Muted),
        RuntimeStatusKind::Warning => ("Warning", BadgeTone::Gold),
        RuntimeStatusKind::Failed => ("Failed", BadgeTone::Crimson),
        RuntimeStatusKind::Disabled => ("Disabled", BadgeTone::Muted),
        RuntimeStatusKind::Unknown => ("Installed", BadgeTone::Neutral),
    }
}

fn loader_label(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::MultiLayerBundle => "Multi-Layer Bundle",
        LoaderKind::HustlerNative => "Hustler Native",
        LoaderKind::VisePlugin => "VISE Plugin",
        LoaderKind::ViseLuau => "Luau Script",
        LoaderKind::VisePackage => "VISE Package",
        LoaderKind::ViseVfs => "VISE VFS",
        LoaderKind::ViseTexture => "VISE Textures",
        LoaderKind::ConfigOnly => "Config-Only",
    }
}

fn loader_tone(kind: LoaderKind) -> BadgeTone {
    match kind {
        LoaderKind::MultiLayerBundle => BadgeTone::Pink,
        LoaderKind::HustlerNative => BadgeTone::Teal,
        LoaderKind::VisePackage => BadgeTone::Violet,
        LoaderKind::ViseLuau => BadgeTone::Gold,
        LoaderKind::ViseVfs | LoaderKind::ViseTexture => BadgeTone::Coral,
        _ => BadgeTone::Neutral,
    }
}

fn short_ver(raw: &str) -> String {
    let t = raw.trim();
    if t.starts_with(['v', 'V']) || !t.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        t.to_string()
    } else {
        format!("v{t}")
    }
}

/// Renders a crisp Vice-Noir keycap sequence like `[Ctrl] + [Shift] + [I]`.
fn paint_keycap_combo(ui: &mut Ui, keys: &[String]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for (i, key) in keys.iter().enumerate() {
            if i > 0 {
                ui.label(
                    RichText::new("+")
                        .font(theme::font_semibold(10.5))
                        .color(theme::text_muted()),
                );
            }
            Frame::new()
                .fill(theme::bg_surface_3())
                .stroke(Stroke::new(1.0, theme::with_alpha(theme::accent_teal(), 140)))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(key)
                            .font(theme::font_mono(11.0))
                            .color(theme::text_primary()),
                    );
                });
        }
    });
}

fn short_timestamp(ts: &str) -> String {
    if ts.len() >= 19 {
        ts[..19].replace('T', " ")
    } else if ts.is_empty() {
        "-".to_string()
    } else {
        ts.to_string()
    }
}

fn compute_config_diff(ed: &ModConfigEditorState) -> Vec<String> {
    if ed.mode == ConfigViewMode::Raw {
        if ed.draft_raw == ed.original_raw {
            return Vec::new();
        }
        let a: Vec<&str> = ed.original_raw.lines().collect();
        let b: Vec<&str> = ed.draft_raw.lines().collect();
        let mut out = vec![
            format!("--- {}", ed.selected_path),
            format!("+++ {}", ed.selected_path),
        ];
        let max_len = a.len().max(b.len());
        for i in 0..max_len {
            let la = a.get(i).copied();
            let lb = b.get(i).copied();
            if la == lb {
                continue;
            }
            if let Some(s) = la {
                out.push(format!("- {s}"));
            }
            if let Some(s) = lb {
                out.push(format!("+ {s}"));
            }
        }
        return out;
    }

    let mut out = Vec::new();
    for f in &ed.fields {
        let k = format!("{}::{}", f.section.as_deref().unwrap_or(""), f.key);
        if let Some(cur) = ed.field_drafts.get(&k) {
            if cur != &f.value {
                let prefix = f
                    .section
                    .as_deref()
                    .map(|s| format!("[{s}] "))
                    .unwrap_or_default();
                out.push(format!("- {prefix}{} = {}", f.key, f.value));
                out.push(format!("+ {prefix}{} = {}", f.key, cur));
            }
        }
    }
    out
}
