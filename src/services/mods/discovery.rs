use crate::core::ini_patch::parse_ini;
use crate::core::paths::LauncherPaths;
use crate::services::mods::registry::{
    FileRole, FileRoot, LoaderKind, ModConfigFormat, ModConfigRef, ModOrigin, ModRecord,
    ModSource, ModsRegistry, OwnedFile, REGISTRY_SCHEMA, ToggleMode, load_registry,
    sanitize_mod_id,
};
use crate::services::mods::vmod;
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use walkdir::WalkDir;

const STREAM_IGNORED_EXTS: &[&str] = &["txt", "md", "ini"];

/// Performs read-only 6-layer live discovery across `bin/` + manifests and merges with any
/// persisted `.launcher/mods-registry.json` metadata. Never mutates disk.
pub fn discover_and_reconcile(paths: &LauncherPaths) -> ModsRegistry {
    let now = Utc::now().to_rfc3339();
    let existing_reg = load_registry(paths);
    let existing_by_id: HashMap<String, ModRecord> = existing_reg
        .as_ref()
        .map(|r| r.mods.iter().cloned().map(|m| (m.id.clone(), m)).collect())
        .unwrap_or_default();
    let transactions = existing_reg
        .as_ref()
        .map(|r| r.transactions.clone())
        .unwrap_or_default();

    let (plugins_rel, scripts_rel) = read_vise_configured_dirs(paths);
    let mut mods: Vec<ModRecord> = Vec::new();
    let mut claimed_bin: HashSet<String> = HashSet::new();

    // 1. VISE Core + Bundled VISE Plugins from `.vise-install-manifest.json`
    discover_vise_core(
        paths,
        &now,
        &existing_by_id,
        &mut mods,
        &mut claimed_bin,
    );

    // 2. Installed `.vmod` packages from `bin/.vise-mods-manifest.json`
    discover_vmod_manifest(
        paths,
        &now,
        &existing_by_id,
        &mut mods,
        &mut claimed_bin,
    );

    // 3. VISE Folder Packages (`bin/packages/<id>/vise.mod.json` & `packages/.disabled/<id>/`)
    discover_vise_packages(
        paths,
        &now,
        &existing_by_id,
        &mut mods,
        &mut claimed_bin,
    );

    // 4. External Manifest Bundle (`bin/mods/WardrobeStudio-setup-state.json`)
    discover_wardrobe_studio_external(
        paths,
        &now,
        &existing_by_id,
        &mut mods,
        &mut claimed_bin,
    );

    // 5. Previously Launcher-Installed mods persisted in `.launcher/mods-registry.json`
    reconcile_launcher_installed(
        paths,
        &existing_by_id,
        &mut mods,
        &mut claimed_bin,
    );

    // 6. Known real-world multi-layer bundles & companion groups
    discover_known_bundles(
        paths,
        &now,
        &plugins_rel,
        &scripts_rel,
        &existing_by_id,
        &mut mods,
        &mut claimed_bin,
    );

    // 7. Standalone remaining files across `bin/mods/`, `bin/plugins/`, `bin/scripts/`,
    // `bin/mods/stream/`, `bin/mods/textures/`, and `.launcher/disabled-staging/`
    discover_standalone_native_mods(paths, &now, &existing_by_id, &mut mods, &mut claimed_bin);
    discover_standalone_plugins(
        paths,
        &now,
        &plugins_rel,
        &existing_by_id,
        &mut mods,
        &mut claimed_bin,
    );
    discover_standalone_scripts(
        paths,
        &now,
        &scripts_rel,
        &existing_by_id,
        &mut mods,
        &mut claimed_bin,
    );
    discover_standalone_stream_and_textures(
        paths,
        &now,
        &existing_by_id,
        &mut mods,
        &mut claimed_bin,
    );

    // Preserve user-configured update sources across rescans and fill local versions
    for m in &mut mods {
        if m.update_source.is_none() {
            if let Some(prev) = existing_by_id.get(&m.id) {
                m.update_source = prev.update_source.clone();
            }
        }
        if m.version.is_none() {
            m.version = detect_local_mod_version(m, paths);
        }
    }

    // Stable deterministic sort: VISE Core first, then Bundles/Packages, then alphabetical
    mods.sort_by(|a, b| {
        let rank = |m: &ModRecord| -> u8 {
            if m.id == "vise-core" {
                0
            } else if m.origin == ModOrigin::ViseCore {
                1
            } else if m.loader_kind == LoaderKind::MultiLayerBundle {
                2
            } else if matches!(m.origin, ModOrigin::VisePackage | ModOrigin::Vmod) {
                3
            } else {
                4
            }
        };
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a.display_name.to_ascii_lowercase().cmp(&b.display_name.to_ascii_lowercase()))
    });

    ModsRegistry {
        schema: REGISTRY_SCHEMA.to_string(),
        last_scanned_utc: now,
        mods,
        transactions,
    }
}

fn read_vise_configured_dirs(paths: &LauncherPaths) -> (String, String) {
    let Ok(bytes) = std::fs::read(paths.bin_vise_ini()) else {
        return ("plugins".to_string(), "scripts".to_string());
    };
    let parsed = parse_ini(&bytes);
    let safe = |val: Option<&str>, fallback: &str| -> String {
        match val {
            Some(v)
                if !v.is_empty()
                    && !v.starts_with('/')
                    && !v.starts_with('\\')
                    && !v.contains("..")
                    && !v.contains(':') =>
            {
                v.replace('\\', "/").trim_matches('/').to_string()
            }
            _ => fallback.to_string(),
        }
    };
    let p = safe(
        parsed
            .get_sectioned("vise", "plugins_dir")
            .or_else(|| parsed.get_flat("plugins_dir")),
        "plugins",
    );
    let s = safe(
        parsed
            .get_sectioned("vise", "scripts_dir")
            .or_else(|| parsed.get_flat("scripts_dir")),
        "scripts",
    );
    (p, s)
}

fn claim(claimed: &mut HashSet<String>, bin_rel: &str) {
    claimed.insert(bin_rel.replace('\\', "/").to_ascii_lowercase());
}

fn is_claimed(claimed: &HashSet<String>, bin_rel: &str) -> bool {
    claimed.contains(&bin_rel.replace('\\', "/").to_ascii_lowercase())
}

fn file_size_or_zero(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn discover_vise_core(
    paths: &LauncherPaths,
    now: &str,
    existing: &HashMap<String, ModRecord>,
    mods: &mut Vec<ModRecord>,
    claimed: &mut HashSet<String>,
) {
    let manifest_path = paths.bin_vise_manifest();
    if !manifest_path.is_file() {
        return;
    }
    let Ok(raw) = std::fs::read_to_string(&manifest_path) else {
        return;
    };
    let trimmed = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return;
    };

    let installed_at = val
        .get("installed_at_utc")
        .and_then(|v| v.as_str())
        .unwrap_or(now)
        .to_string();
    let bundle_name = val
        .get("bundle_name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let vise_version = std::fs::read_to_string(paths.bin_vise_bundle())
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("version").and_then(|x| x.as_str()).map(|x| x.to_string()));

    let hashes = val.get("file_hashes").and_then(|v| v.as_object());
    let files_arr = val.get("installed_files").and_then(|v| v.as_array());

    let mut manifest_files: Vec<String> = Vec::new();
    if let Some(arr) = files_arr {
        for item in arr {
            if let Some(s) = item.as_str() {
                manifest_files.push(s.replace('\\', "/"));
            }
        }
    } else if let Some(map) = hashes {
        for k in map.keys() {
            manifest_files.push(k.replace('\\', "/"));
        }
    }

    let mut core_owned: Vec<OwnedFile> = Vec::new();
    let mut bundled_plugins: Vec<(String, Option<String>)> = Vec::new();

    for rel in &manifest_files {
        let hash = hashes
            .and_then(|m| m.get(rel))
            .and_then(|v| v.as_str())
            .map(|s| s.to_ascii_lowercase());
        let low = rel.to_ascii_lowercase();

        // Expose individual bundled VISE `.asi` plugins separately so users can toggle
        // `vise-vfs.asi`, `vise-textures.asi`, `vise-console.asi`, `hello.asi`, etc.
        if (low.starts_with("plugins/") || low.starts_with("plugins/.disabled/"))
            && low.ends_with(".asi")
        {
            let file_name = Path::new(rel)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(rel);
            let canonical_rel = format!("plugins/{file_name}");
            claim(claimed, &canonical_rel);
            claim(claimed, &format!("plugins/.disabled/{file_name}"));
            bundled_plugins.push((canonical_rel, hash));
            continue;
        }

        claim(claimed, rel);
        let abs = paths.bin_dir().join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        let role = if low.ends_with(".dll") {
            FileRole::Binary
        } else if low.ends_with(".ini") || low.ends_with(".json") {
            FileRole::Config
        } else if low.starts_with("scripts/lib/") {
            FileRole::Lib
        } else if low.ends_with(".luau") {
            FileRole::Script
        } else {
            FileRole::Asset
        };
        core_owned.push(OwnedFile {
            rel_path: rel.clone(),
            root: FileRoot::Bin,
            role,
            sha256_installed: hash,
            size_bytes: file_size_or_zero(&abs),
            toggle_mode: ToggleMode::Stay,
            preserve_on_uninstall: true,
            disabled_rel_path: None,
        });
    }

    let xinput_active = paths.bin_xinput_dll().is_file();
    let mut core_configs = Vec::new();
    if paths.bin_vise_ini().is_file() {
        core_configs.push(ModConfigRef {
            path: "bin/vise.ini".to_string(),
            label: "VISE Core Config (vise.ini)".to_string(),
            format: ModConfigFormat::Ini,
            hot_reload: false,
            has_hotkeys: false,
        });
    }
    if paths.bin_vicehook_ini().is_file() {
        core_configs.push(ModConfigRef {
            path: "bin/ViceHook.ini".to_string(),
            label: "ViceHook Reload Hotkey (ViceHook.ini)".to_string(),
            format: ModConfigFormat::Ini,
            hot_reload: false,
            has_hotkeys: true,
        });
    }

    mods.push(ModRecord {
        id: "vise-core".to_string(),
        display_name: "VISE Core Runtime & ViceHook Bridge".to_string(),
        version: vise_version.clone(),
        author: Some("VISE".to_string()),
        description: Some(
            "Core VISE script extender (`xinput1_4.dll`, `vise_core.dll`, `ViceHook.dll`, profiles & standard libraries)."
                .to_string(),
        ),
        origin: ModOrigin::ViseCore,
        loader_kind: LoaderKind::MultiLayerBundle,
        enabled: xinput_active,
        protected: true,
        has_external_game_files: false,
        entry_points: vec![
            "xinput1_4.dll".to_string(),
            "vise_core.dll".to_string(),
            "ViceHook.dll".to_string(),
        ],
        owned_files: core_owned,
        config_files: core_configs,
        log_sources: vec!["bin/vise.log".to_string()],
        dependencies: Vec::new(),
        conflicts: Vec::new(),
        installed_at_utc: installed_at.clone(),
        updated_at_utc: now.to_string(),
        source: ModSource {
            kind: "vise_bundle".to_string(),
            original_name: bundle_name.clone(),
            ..Default::default()
        },
        update_source: None,
        notes: vec![
            "Managed by bin/.vise-install-manifest.json (read-only Integrity Doctor).".to_string(),
        ],
    });

    // Register each bundled VISE plugin as an individual toggleable entry
    let mut seen_plugin = HashSet::new();
    for (canonical_rel, sha) in bundled_plugins {
        let low = canonical_rel.to_ascii_lowercase();
        if !seen_plugin.insert(low) {
            continue;
        }
        let file_name = Path::new(&canonical_rel)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&canonical_rel);
        let stem = Path::new(file_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(file_name);
        let id = sanitize_mod_id(stem);
        let active_abs = paths.bin_dir().join(canonical_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        let dis_rel = format!("plugins/.disabled/{file_name}");
        let dis_abs = paths.bin_dir().join(dis_rel.replace('/', std::path::MAIN_SEPARATOR_STR));

        let (enabled, disabled_rel_path, size) = if active_abs.is_file() {
            (true, None, file_size_or_zero(&active_abs))
        } else if dis_abs.is_file() {
            (false, Some(dis_rel), file_size_or_zero(&dis_abs))
        } else {
            continue;
        };

        let (display_name, desc, protected) = match id.as_str() {
            "vise-luau" => (
                "VISE Luau Script Host (vise-luau.asi)".to_string(),
                "Hosts all bin/scripts/*.luau scripts and VISE package scripts.",
                true,
            ),
            "vise-menu" => (
                "VISE Overlay Menu (vise-menu.asi)".to_string(),
                "Built-in VISE overlay trainer & Extensions menu host.",
                false,
            ),
            "vise-mnk" => (
                "VISE Mouse & Keyboard (vise-mnk.asi)".to_string(),
                "Fallback MnK input plugin (auto-standby when TrueKeys or bindings.ini is active).",
                false,
            ),
            "vise-textures" => (
                "VISE Texture Loader (vise-textures.asi)".to_string(),
                "Loads .dgtex texture overrides from bin/mods/textures/.",
                false,
            ),
            "vise-vfs" => (
                "VISE Virtual File System (vise-vfs.asi)".to_string(),
                "Loads RAGE mount overrides (mods/) and Layer 2 streaming overrides (mods/stream/).",
                false,
            ),
            "vise-console" => (
                "VISE Debug Console (vise-console.asi)".to_string(),
                "Optional developer console plugin.",
                false,
            ),
            "hello" => (
                "VISE Sample Plugin (hello.asi)".to_string(),
                "Bundled example plugin (disabled by default).",
                false,
            ),
            _ => (
                format!("{stem} ({file_name})"),
                "VISE bundled plugin.",
                false,
            ),
        };

        let prev = existing.get(&id);
        mods.push(ModRecord {
            id: id.clone(),
            display_name,
            version: vise_version.clone(),
            author: Some("VISE".to_string()),
            description: Some(desc.to_string()),
            origin: ModOrigin::ViseCore,
            loader_kind: LoaderKind::VisePlugin,
            enabled,
            protected,
            has_external_game_files: false,
            entry_points: vec![canonical_rel.clone()],
            owned_files: vec![OwnedFile {
                rel_path: canonical_rel,
                root: FileRoot::Bin,
                role: FileRole::Binary,
                sha256_installed: sha,
                size_bytes: size,
                toggle_mode: ToggleMode::DotDisabled,
                preserve_on_uninstall: true,
                disabled_rel_path,
            }],
            config_files: Vec::new(),
            log_sources: vec!["bin/vise.log".to_string()],
            dependencies: vec!["vise-core".to_string()],
            conflicts: Vec::new(),
            installed_at_utc: prev
                .map(|p| p.installed_at_utc.clone())
                .unwrap_or_else(|| installed_at.clone()),
            updated_at_utc: now.to_string(),
            source: ModSource {
                kind: "vise_bundle".to_string(),
                original_name: bundle_name.clone(),
                ..Default::default()
            },
            update_source: None,
            notes: Vec::new(),
        });
    }
}

fn discover_vmod_manifest(
    paths: &LauncherPaths,
    now: &str,
    existing: &HashMap<String, ModRecord>,
    mods: &mut Vec<ModRecord>,
    claimed: &mut HashSet<String>,
) {
    let Ok(records) = vmod::read_vmod_manifest(paths) else {
        return;
    };
    for rec in records {
        let mut owned_files = Vec::new();
        let mut entry_points = Vec::new();
        let mut any_active = false;
        let mut any_disabled = false;

        for (rel, digest) in &rec.files {
            claim(claimed, rel);
            let low = rel.to_ascii_lowercase();
            let (role, toggle_mode) = classify_bin_rel_role_and_toggle(&low);
            let mut f = OwnedFile {
                rel_path: rel.clone(),
                root: FileRoot::Bin,
                role,
                sha256_installed: Some(digest.clone()),
                size_bytes: 0,
                toggle_mode,
                preserve_on_uninstall: false,
                disabled_rel_path: None,
            };

            let active = f.active_path(paths);
            if let Some(ref act) = active {
                if act.is_file() {
                    f.size_bytes = file_size_or_zero(act);
                    if toggle_mode != ToggleMode::Stay {
                        any_active = true;
                    }
                } else if let Some((dis_abs, dis_rel)) = f.compute_disabled_target(&rec.id, paths) {
                    if dis_abs.is_file() {
                        f.size_bytes = file_size_or_zero(&dis_abs);
                        f.disabled_rel_path = Some(dis_rel.clone());
                        if !dis_rel.starts_with(".launcher/") {
                            claim(claimed, &dis_rel);
                        }
                        any_disabled = true;
                    }
                }
            }

            if matches!(role, FileRole::Binary | FileRole::Script) {
                entry_points.push(rel.clone());
            }
            owned_files.push(f);
        }

        let enabled = any_active || !any_disabled;
        let loader_kind = infer_loader_kind(&owned_files);
        let prev = existing.get(&rec.id);
        let mut notes = Vec::new();
        if !enabled {
            notes.push(
                "Disabled via launcher; bin/.vise-mods-manifest.json entry preserved (CLI `vise-manage mod verify` will report payloads missing until re-enabled)."
                    .to_string(),
            );
        }

        mods.push(ModRecord {
            id: rec.id.clone(),
            display_name: rec.name.clone(),
            version: Some(rec.version.clone()),
            author: Some(rec.author.clone()),
            description: None,
            origin: ModOrigin::Vmod,
            loader_kind,
            enabled,
            protected: false,
            has_external_game_files: false,
            entry_points,
            owned_files,
            config_files: Vec::new(),
            log_sources: vec!["bin/vise.log".to_string()],
            dependencies: rec.depends.clone(),
            conflicts: Vec::new(),
            installed_at_utc: prev
                .map(|p| p.installed_at_utc.clone())
                .unwrap_or_else(|| now.to_string()),
            updated_at_utc: now.to_string(),
            source: prev
                .map(|p| p.source.clone())
                .unwrap_or_else(|| ModSource {
                    kind: "vmod".to_string(),
                    ..Default::default()
                }),
            update_source: None,
            notes,
        });
    }
}

fn discover_vise_packages(
    paths: &LauncherPaths,
    now: &str,
    existing: &HashMap<String, ModRecord>,
    mods: &mut Vec<ModRecord>,
    claimed: &mut HashSet<String>,
) {
    let pkg_root = paths.bin_packages_dir();
    let dis_root = pkg_root.join(".disabled");

    let mut active_ids: HashSet<String> = HashSet::new();

    // Active packages first
    if let Ok(rd) = std::fs::read_dir(&pkg_root) {
        for entry in rd.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let folder_name = entry.file_name().to_string_lossy().to_string();
            if folder_name.starts_with('.') {
                continue;
            }
            if let Some(rec) =
                load_vise_package_dir(paths, &dir, &folder_name, true, now, existing, claimed)
            {
                active_ids.insert(rec.id.to_ascii_lowercase());
                mods.push(rec);
            }
        }
    }

    // Disabled packages in `bin/packages/.disabled/<id>/`
    if let Ok(rd) = std::fs::read_dir(&dis_root) {
        for entry in rd.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let folder_name = entry.file_name().to_string_lossy().to_string();
            if folder_name.starts_with('.') {
                continue;
            }
            if active_ids.contains(&folder_name.to_ascii_lowercase()) {
                // Shadowed disabled copy — note it on the active package record!
                if let Some(active_mod) = mods
                    .iter_mut()
                    .find(|m| m.id.eq_ignore_ascii_case(&folder_name))
                {
                    active_mod.notes.push(format!(
                        "Shadowed disabled copy exists in bin/packages/.disabled/{folder_name} (ignored by VISE)."
                    ));
                }
                continue;
            }
            if let Some(rec) =
                load_vise_package_dir(paths, &dir, &folder_name, false, now, existing, claimed)
            {
                mods.push(rec);
            }
        }
    }
}

fn load_vise_package_dir(
    paths: &LauncherPaths,
    dir: &Path,
    folder_name: &str,
    enabled: bool,
    now: &str,
    existing: &HashMap<String, ModRecord>,
    claimed: &mut HashSet<String>,
) -> Option<ModRecord> {
    let manifest_path = dir.join("vise.mod.json");
    if !manifest_path.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&manifest_path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&text).ok()?;
    let id = val
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or(folder_name)
        .to_string();
    let display_name = val
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&id)
        .to_string();
    let version = val
        .get("version")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let mut entry_points = Vec::new();
    if let Some(entry) = val.get("entry").and_then(|v| v.as_str()) {
        entry_points.push(format!("packages/{folder_name}/{entry}"));
    }
    if let Some(plugins) = val.get("plugins").and_then(|v| v.as_array()) {
        for p in plugins {
            if let Some(ps) = p.as_str() {
                entry_points.push(format!("packages/{folder_name}/{ps}"));
            }
        }
    }

    let mut owned_files = Vec::new();
    for entry in WalkDir::new(dir).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(sub_rel) = entry.path().strip_prefix(dir) else {
            continue;
        };
        let sub_posix = sub_rel.to_string_lossy().replace('\\', "/");
        let canonical_rel = format!("packages/{folder_name}/{sub_posix}");
        claim(claimed, &canonical_rel);
        let disabled_rel = if enabled {
            None
        } else {
            let d = format!("packages/.disabled/{folder_name}/{sub_posix}");
            claim(claimed, &d);
            Some(d)
        };
        let low = sub_posix.to_ascii_lowercase();
        let role = if low == "vise.mod.json" {
            FileRole::Manifest
        } else if low.ends_with(".asi") || low.ends_with(".dll") {
            FileRole::Binary
        } else if low.starts_with("scripts/lib/") {
            FileRole::Lib
        } else if low.ends_with(".luau") {
            FileRole::Script
        } else if low.ends_with(".ini") || low.ends_with(".json") {
            FileRole::Config
        } else {
            FileRole::Asset
        };
        owned_files.push(OwnedFile {
            rel_path: canonical_rel,
            root: FileRoot::Bin,
            role,
            sha256_installed: None,
            size_bytes: file_size_or_zero(entry.path()),
            toggle_mode: ToggleMode::DotDisabled,
            preserve_on_uninstall: false,
            disabled_rel_path: disabled_rel,
        });
    }

    let mut notes = Vec::new();
    if !id.eq_ignore_ascii_case(folder_name) {
        notes.push(format!(
            "Package id '{id}' does not match folder name '{folder_name}' (VISE requires exact match)."
        ));
    }

    let prev = existing.get(&id);
    let mut deps = vec!["vise-core".to_string()];
    if val.get("entry").is_some() {
        deps.push("vise-luau".to_string());
    }
    let _ = paths;

    Some(ModRecord {
        id: id.clone(),
        display_name,
        version,
        author: val
            .get("author")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        description: Some(format!("VISE Package (`bin/packages/{folder_name}`).")),
        origin: ModOrigin::VisePackage,
        loader_kind: LoaderKind::VisePackage,
        enabled,
        protected: false,
        has_external_game_files: false,
        entry_points,
        owned_files,
        config_files: Vec::new(),
        log_sources: vec!["bin/vise.log".to_string()],
        dependencies: deps,
        conflicts: Vec::new(),
        installed_at_utc: prev
            .map(|p| p.installed_at_utc.clone())
            .unwrap_or_else(|| now.to_string()),
        updated_at_utc: now.to_string(),
        source: prev
            .map(|p| p.source.clone())
            .unwrap_or_else(|| ModSource {
                kind: "vise_package".to_string(),
                ..Default::default()
            }),
        update_source: None,
        notes,
    })
}

fn discover_wardrobe_studio_external(
    paths: &LauncherPaths,
    now: &str,
    existing: &HashMap<String, ModRecord>,
    mods: &mut Vec<ModRecord>,
    claimed: &mut HashSet<String>,
) {
    let state_path = paths.bin_mods_dir().join("WardrobeStudio-setup-state.json");
    if !state_path.is_file() {
        return;
    }
    let Ok(text) = std::fs::read_to_string(&state_path) else {
        return;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) else {
        return;
    };

    claim(claimed, "mods/WardrobeStudio-setup-state.json");

    let backup_path = val
        .get("backup")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let edition = val
        .get("edition")
        .and_then(|v| v.as_str())
        .unwrap_or("standard");
    let setup_ver = val
        .get("setup")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let mut owned_files: Vec<OwnedFile> = Vec::new();
    let mut entry_points: Vec<String> = Vec::new();
    let mut has_game_files = false;
    let mut active_entries = 0usize;
    let mut disabled_entries = 0usize;

    let mut add_bin_entry = |bin_rel: String, sha: Option<String>| {
        let bin_rel_clean = bin_rel.replace('\\', "/");
        claim(claimed, &bin_rel_clean);
        let low = bin_rel_clean.to_ascii_lowercase();
        let is_entry = (low.starts_with("mods/") && !low[5..].contains('/') && (low.ends_with(".dll") || low.ends_with(".asi")))
            || (low.starts_with("plugins/") && !low[8..].contains('/') && low.ends_with(".asi"));
        let role = if is_entry {
            FileRole::Binary
        } else if low.starts_with("mods/rpf/") {
            FileRole::Rpf
        } else if low.ends_with(".ini") || low.ends_with(".json") {
            FileRole::Config
        } else {
            FileRole::Asset
        };
        let toggle_mode = if is_entry {
            ToggleMode::DotDisabled
        } else {
            ToggleMode::Stay
        };

        let mut of = OwnedFile {
            rel_path: bin_rel_clean.clone(),
            root: FileRoot::Bin,
            role,
            sha256_installed: sha,
            size_bytes: 0,
            toggle_mode,
            preserve_on_uninstall: false,
            disabled_rel_path: None,
        };

        let active_abs = paths.bin_dir().join(bin_rel_clean.replace('/', std::path::MAIN_SEPARATOR_STR));
        if active_abs.is_file() {
            of.size_bytes = file_size_or_zero(&active_abs);
            if is_entry {
                active_entries += 1;
            }
        } else if is_entry {
            if let Some((dis_abs, dis_rel)) = of.compute_disabled_target("wardrobe-studio", paths) {
                if dis_abs.is_file() {
                    of.size_bytes = file_size_or_zero(&dis_abs);
                    of.disabled_rel_path = Some(dis_rel.clone());
                    claim(claimed, &dis_rel);
                    disabled_entries += 1;
                }
            }
        }
        if is_entry {
            entry_points.push(bin_rel_clean);
        }
        owned_files.push(of);
    };

    let mut game_owned: Vec<OwnedFile> = Vec::new();
    // Parse `installed` object (`<game>/...`, `<mods>/../plugins/...`, `<mods>/rpf/...`)
    if let Some(inst) = val.get("installed").and_then(|v| v.as_object()) {
        for (raw_k, raw_sha) in inst {
            let sha = raw_sha.as_str().map(|s| s.to_ascii_lowercase());
            if let Some(game_rel) = raw_k.strip_prefix("<game>/") {
                has_game_files = true;
                game_owned.push(OwnedFile {
                    rel_path: game_rel.to_string(),
                    root: FileRoot::Game,
                    role: if game_rel.ends_with(".rpf") {
                        FileRole::Rpf
                    } else {
                        FileRole::Asset
                    },
                    sha256_installed: sha,
                    size_bytes: 0,
                    toggle_mode: ToggleMode::Stay,
                    preserve_on_uninstall: true,
                    disabled_rel_path: None,
                });
            } else if let Some(plug_rel) = raw_k.strip_prefix("<mods>/../plugins/") {
                add_bin_entry(format!("plugins/{plug_rel}"), sha);
            } else if let Some(mods_rel) = raw_k.strip_prefix("<mods>/") {
                add_bin_entry(format!("mods/{mods_rel}"), sha);
            }
        }
    }

    // Parse `plugin` object (`UiKit.dll`, `../plugins/WardrobeStudio.asi`, `fonts/...`, etc.)
    if let Some(plugs) = val.get("plugin").and_then(|v| v.as_object()) {
        for (raw_k, raw_sha) in plugs {
            let sha = raw_sha.as_str().map(|s| s.to_ascii_lowercase());
            if let Some(plug_rel) = raw_k.strip_prefix("../plugins/") {
                add_bin_entry(format!("plugins/{plug_rel}"), sha);
            } else {
                add_bin_entry(format!("mods/{raw_k}"), sha);
            }
        }
    }
    drop(add_bin_entry);
    owned_files.extend(game_owned);

    // Also attach `WardrobeStudio.ini` + `WardrobeStudio-setup-state.json`
    let ws_ini = paths.bin_plugins_dir().join("WardrobeStudio.ini");
    let mut config_files = Vec::new();
    if ws_ini.is_file() {
        claim(claimed, "plugins/WardrobeStudio.ini");
        config_files.push(ModConfigRef {
            path: "bin/plugins/WardrobeStudio.ini".to_string(),
            label: "Wardrobe Studio Settings (WardrobeStudio.ini)".to_string(),
            format: ModConfigFormat::Ini,
            hot_reload: false,
            has_hotkeys: true,
        });
        owned_files.push(OwnedFile {
            rel_path: "plugins/WardrobeStudio.ini".to_string(),
            root: FileRoot::Bin,
            role: FileRole::Config,
            sha256_installed: None,
            size_bytes: file_size_or_zero(&ws_ini),
            toggle_mode: ToggleMode::Stay,
            preserve_on_uninstall: true,
            disabled_rel_path: None,
        });
    }
    owned_files.push(OwnedFile {
        rel_path: "mods/WardrobeStudio-setup-state.json".to_string(),
        root: FileRoot::Bin,
        role: FileRole::Manifest,
        sha256_installed: None,
        size_bytes: file_size_or_zero(&state_path),
        toggle_mode: ToggleMode::Stay,
        preserve_on_uninstall: true,
        disabled_rel_path: None,
    });

    let mut log_sources = vec!["bin/vise.log".to_string()];
    if paths.bin_mods_dir().join("WardrobeStudioArchives.log").is_file() {
        log_sources.push("bin/mods/WardrobeStudioArchives.log".to_string());
    }
    if paths.bin_plugins_dir().join("WorldOutfits.log").is_file() {
        log_sources.push("bin/plugins/WorldOutfits.log".to_string());
    }

    let enabled = active_entries > 0 || disabled_entries == 0;
    let prev = existing.get("wardrobe-studio");
    let mut notes = vec![format!(
        "External installer manifest ({edition}) — owns files inside read-only <game>/pack/wardrobe000/."
    )];
    if has_game_files {
        notes.push(
            "Toggling only disables bin/ entry points; use ws-setup to uninstall <game> files safely."
                .to_string(),
        );
    }

    mods.push(ModRecord {
        id: "wardrobe-studio".to_string(),
        display_name: "Wardrobe Studio & WorldOutfits".to_string(),
        version: setup_ver,
        author: None,
        description: Some(
            "Multi-layer wardrobe & world outfits bundle (Archives DLL, UiKit, Plugins, rebuilt RPF, and <game> pack)."
                .to_string(),
        ),
        origin: ModOrigin::ExternalManifest,
        loader_kind: LoaderKind::MultiLayerBundle,
        enabled,
        protected: false,
        has_external_game_files: has_game_files,
        entry_points,
        owned_files,
        config_files,
        log_sources,
        dependencies: vec!["vise-core".to_string()],
        conflicts: Vec::new(),
        installed_at_utc: prev
            .map(|p| p.installed_at_utc.clone())
            .unwrap_or_else(|| {
                val.get("time")
                    .and_then(|v| v.as_str())
                    .unwrap_or(now)
                    .to_string()
            }),
        updated_at_utc: now.to_string(),
        source: ModSource {
            kind: "external_manifest".to_string(),
            external_manifest_path: Some("bin/mods/WardrobeStudio-setup-state.json".to_string()),
            external_backup_path: backup_path,
            ..Default::default()
        },
        update_source: None,
        notes,
    });
}

fn reconcile_launcher_installed(
    paths: &LauncherPaths,
    existing: &HashMap<String, ModRecord>,
    mods: &mut Vec<ModRecord>,
    claimed: &mut HashSet<String>,
) {
    let already_ids: HashSet<String> = mods.iter().map(|m| m.id.to_ascii_lowercase()).collect();
    for rec in existing.values() {
        if rec.origin != ModOrigin::LauncherInstalled {
            continue;
        }
        if already_ids.contains(&rec.id.to_ascii_lowercase()) {
            continue;
        }
        let mut updated = rec.clone();
        let mut any_exists = false;
        let mut any_active_toggleable = false;
        let mut any_disabled_toggleable = false;

        for f in &mut updated.owned_files {
            if f.root == FileRoot::Bin {
                claim(claimed, &f.rel_path);
            }
            let active = f.active_path(paths);
            if let Some(ref act) = active {
                if act.is_file() {
                    any_exists = true;
                    f.size_bytes = file_size_or_zero(act);
                    f.disabled_rel_path = None;
                    if f.toggle_mode != ToggleMode::Stay {
                        any_active_toggleable = true;
                    }
                    continue;
                }
            }
            if let Some((dis_abs, dis_rel)) = f.compute_disabled_target(&updated.id, paths) {
                if dis_abs.is_file() {
                    any_exists = true;
                    f.size_bytes = file_size_or_zero(&dis_abs);
                    f.disabled_rel_path = Some(dis_rel.clone());
                    if !dis_rel.starts_with(".launcher/") {
                        claim(claimed, &dis_rel);
                    }
                    any_disabled_toggleable = true;
                }
            }
        }

        if any_exists {
            if any_active_toggleable || any_disabled_toggleable {
                updated.enabled = any_active_toggleable;
            }
            mods.push(updated);
        }
    }
}

/// Checks whether a top-level toggleable file exists in `<dir>/<name>` or `<dir>/.disabled/<name>`.
/// Returns `Some((is_active, bin_rel_active, Option<bin_rel_disabled>, size))`.
fn probe_dot_disabled(
    paths: &LauncherPaths,
    subdir: &str,
    filename: &str,
) -> Option<(bool, String, Option<String>, u64)> {
    let active_rel = format!("{subdir}/{filename}");
    let active_abs = paths.bin_dir().join(active_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    if active_abs.is_file() {
        return Some((true, active_rel, None, file_size_or_zero(&active_abs)));
    }
    let dis_rel = format!("{subdir}/.disabled/{filename}");
    let dis_abs = paths.bin_dir().join(dis_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    if dis_abs.is_file() {
        return Some((false, active_rel, Some(dis_rel), file_size_or_zero(&dis_abs)));
    }
    None
}

fn collect_subdir_files(
    paths: &LauncherPaths,
    bin_sub: &str,
    role: FileRole,
    preserve_on_uninstall: bool,
    claimed: &mut HashSet<String>,
    out: &mut Vec<OwnedFile>,
) {
    let abs = paths.bin_dir().join(bin_sub.replace('/', std::path::MAIN_SEPARATOR_STR));
    if !abs.is_dir() {
        return;
    }
    for entry in WalkDir::new(&abs).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(paths.bin_dir()) else {
            continue;
        };
        let rel_posix = rel.to_string_lossy().replace('\\', "/");
        if is_claimed(claimed, &rel_posix) {
            continue;
        }
        claim(claimed, &rel_posix);
        out.push(OwnedFile {
            rel_path: rel_posix,
            root: FileRoot::Bin,
            role,
            sha256_installed: None,
            size_bytes: file_size_or_zero(entry.path()),
            toggle_mode: ToggleMode::Stay,
            preserve_on_uninstall,
            disabled_rel_path: None,
        });
    }
}

fn discover_known_bundles(
    paths: &LauncherPaths,
    now: &str,
    plugins_rel: &str,
    scripts_rel: &str,
    existing: &HashMap<String, ModRecord>,
    mods: &mut Vec<ModRecord>,
    claimed: &mut HashSet<String>,
) {
    // 1. ViceHustling / Drug Empire (`drug-inv.asi` + `drug_*.luau` + `scripts/lib/drug_*` + `.data/drug_*`)
    {
        let mut owned = Vec::new();
        let mut entries = Vec::new();
        let mut active_cnt = 0usize;
        let mut dis_cnt = 0usize;

        if !is_claimed(claimed, &format!("{plugins_rel}/drug-inv.asi")) {
            if let Some((act, rel, dis, sz)) = probe_dot_disabled(paths, plugins_rel, "drug-inv.asi") {
                claim(claimed, &rel);
                if let Some(ref d) = dis {
                    claim(claimed, d);
                }
                if act { active_cnt += 1; } else { dis_cnt += 1; }
                entries.push(rel.clone());
                owned.push(OwnedFile {
                    rel_path: rel,
                    root: FileRoot::Bin,
                    role: FileRole::Binary,
                    sha256_installed: None,
                    size_bytes: sz,
                    toggle_mode: ToggleMode::DotDisabled,
                    preserve_on_uninstall: false,
                    disabled_rel_path: dis,
                });
            }
        }

        // Scan scripts/ & scripts/.disabled/ for `drug_*`
        for (dir_sub, is_dis) in [
            (scripts_rel.to_string(), false),
            (format!("{scripts_rel}/.disabled"), true),
        ] {
            let abs = paths.bin_dir().join(dir_sub.replace('/', std::path::MAIN_SEPARATOR_STR));
            if let Ok(rd) = std::fs::read_dir(&abs) {
                for e in rd.flatten() {
                    let p = e.path();
                    if !p.is_file() {
                        continue;
                    }
                    let name = e.file_name().to_string_lossy().to_string();
                    if !name.to_ascii_lowercase().starts_with("drug_") {
                        continue;
                    }
                    let canonical = format!("{scripts_rel}/{name}");
                    if is_claimed(claimed, &canonical) {
                        continue;
                    }
                    claim(claimed, &canonical);
                    let is_luau = name.to_ascii_lowercase().ends_with(".luau");
                    let dis_rel = if is_dis {
                        let d = format!("{scripts_rel}/.disabled/{name}");
                        claim(claimed, &d);
                        Some(d)
                    } else {
                        None
                    };
                    if is_luau {
                        if !is_dis { active_cnt += 1; } else { dis_cnt += 1; }
                        entries.push(canonical.clone());
                    }
                    owned.push(OwnedFile {
                        rel_path: canonical,
                        root: FileRoot::Bin,
                        role: if is_luau { FileRole::Script } else { FileRole::Asset },
                        sha256_installed: None,
                        size_bytes: file_size_or_zero(&p),
                        toggle_mode: if is_luau { ToggleMode::DotDisabled } else { ToggleMode::Stay },
                        preserve_on_uninstall: false,
                        disabled_rel_path: dis_rel,
                    });
                }
            }
        }

        if !owned.is_empty() {
            collect_subdir_files(
                paths,
                &format!("{scripts_rel}/drug_sounds"),
                FileRole::Asset,
                false,
                claimed,
                &mut owned,
            );
            // Extra `scripts/lib/drug_*.luau`
            let lib_dir = paths.bin_dir().join(format!("{scripts_rel}\\lib"));
            if let Ok(rd) = std::fs::read_dir(&lib_dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if !p.is_file() {
                        continue;
                    }
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.to_ascii_lowercase().starts_with("drug_") {
                        let rel = format!("{scripts_rel}/lib/{name}");
                        if !is_claimed(claimed, &rel) {
                            claim(claimed, &rel);
                            owned.push(OwnedFile {
                                rel_path: rel,
                                root: FileRoot::Bin,
                                role: FileRole::Lib,
                                sha256_installed: None,
                                size_bytes: file_size_or_zero(&p),
                                toggle_mode: ToggleMode::Stay,
                                preserve_on_uninstall: false,
                                disabled_rel_path: None,
                            });
                        }
                    }
                }
            }
            // Persistent save data in `scripts/.data/drug_*`
            let data_dir = paths.bin_dir().join(format!("{scripts_rel}\\.data"));
            if let Ok(rd) = std::fs::read_dir(&data_dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if !p.is_file() {
                        continue;
                    }
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.to_ascii_lowercase().starts_with("drug_") {
                        let rel = format!("{scripts_rel}/.data/{name}");
                        claim(claimed, &rel);
                        owned.push(OwnedFile {
                            rel_path: rel,
                            root: FileRoot::Bin,
                            role: FileRole::Data,
                            sha256_installed: None,
                            size_bytes: file_size_or_zero(&p),
                            toggle_mode: ToggleMode::Stay,
                            preserve_on_uninstall: true,
                            disabled_rel_path: None,
                        });
                    }
                }
            }

            let prev = existing.get("vice-hustling");
            mods.push(ModRecord {
                id: "vice-hustling".to_string(),
                display_name: "Vice Hustling (Drug Empire Suite)".to_string(),
                version: None,
                author: None,
                description: Some(
                    "Multi-layer suite (`drug-inv.asi` + 13 Luau scripts + 23 helper modules + audio/UI assets + save data)."
                        .to_string(),
                ),
                origin: ModOrigin::Discovered,
                loader_kind: LoaderKind::MultiLayerBundle,
                enabled: active_cnt > 0 || dis_cnt == 0,
                protected: false,
                has_external_game_files: false,
                entry_points: entries,
                owned_files: owned,
                config_files: Vec::new(),
                log_sources: vec!["bin/vise.log".to_string()],
                dependencies: vec!["vise-core".to_string(), "vise-luau".to_string()],
                conflicts: Vec::new(),
                installed_at_utc: prev
                    .map(|p| p.installed_at_utc.clone())
                    .unwrap_or_else(|| now.to_string()),
                updated_at_utc: now.to_string(),
                source: ModSource {
                    kind: "discovered".to_string(),
                    ..Default::default()
                },
                update_source: None,
                notes: vec!["scripts/.data/drug_* state files are preserved on disable/uninstall.".to_string()],
            });
        }
    }

    // 2. Mandy's ReLove (`mandy-love.asi` + `protagonist-swap.ini` + `mandys-relove-reset.luau`)
    if let Some((act_p, rel_p, dis_p, sz_p)) = probe_dot_disabled(paths, plugins_rel, "mandy-love.asi")
    {
        if !is_claimed(claimed, &rel_p) {
            claim(claimed, &rel_p);
            if let Some(ref d) = dis_p { claim(claimed, d); }
            let mut entries = vec![rel_p.clone()];
            let mut owned = vec![OwnedFile {
                rel_path: rel_p,
                root: FileRoot::Bin,
                role: FileRole::Binary,
                sha256_installed: None,
                size_bytes: sz_p,
                toggle_mode: ToggleMode::DotDisabled,
                preserve_on_uninstall: false,
                disabled_rel_path: dis_p,
            }];
            let mut active_cnt = usize::from(act_p);
            if let Some((act_s, rel_s, dis_s, sz_s)) =
                probe_dot_disabled(paths, scripts_rel, "mandys-relove-reset.luau")
            {
                claim(claimed, &rel_s);
                if let Some(ref d) = dis_s { claim(claimed, d); }
                if act_s { active_cnt += 1; }
                entries.push(rel_s.clone());
                owned.push(OwnedFile {
                    rel_path: rel_s,
                    root: FileRoot::Bin,
                    role: FileRole::Script,
                    sha256_installed: None,
                    size_bytes: sz_s,
                    toggle_mode: ToggleMode::DotDisabled,
                    preserve_on_uninstall: false,
                    disabled_rel_path: dis_s,
                });
            }
            let mut configs = Vec::new();
            let ini_rel = format!("{plugins_rel}/protagonist-swap.ini");
            let ini_abs = paths.bin_dir().join(ini_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
            if ini_abs.is_file() {
                claim(claimed, &ini_rel);
                configs.push(ModConfigRef {
                    path: format!("bin/{ini_rel}"),
                    label: "Protagonist Swap (protagonist-swap.ini)".to_string(),
                    format: ModConfigFormat::Ini,
                    hot_reload: true,
                    has_hotkeys: false,
                });
                owned.push(OwnedFile {
                    rel_path: ini_rel,
                    root: FileRoot::Bin,
                    role: FileRole::Config,
                    sha256_installed: None,
                    size_bytes: file_size_or_zero(&ini_abs),
                    toggle_mode: ToggleMode::Stay,
                    preserve_on_uninstall: true,
                    disabled_rel_path: None,
                });
            }
            let mut logs = vec!["bin/vise.log".to_string()];
            if paths.bin_dir().join(format!("{plugins_rel}\\protagonist-swap.log")).is_file() {
                logs.push(format!("bin/{plugins_rel}/protagonist-swap.log"));
            }
            let prev = existing.get("mandys-relove");
            mods.push(ModRecord {
                id: "mandys-relove".to_string(),
                display_name: "Mandy's ReLove (Protagonist Swap)".to_string(),
                version: None,
                author: None,
                description: Some("Protagonist swap plugin + VISE menu reset companion script.".to_string()),
                origin: ModOrigin::Discovered,
                loader_kind: LoaderKind::MultiLayerBundle,
                enabled: active_cnt > 0,
                protected: false,
                has_external_game_files: false,
                entry_points: entries,
                owned_files: owned,
                config_files: configs,
                log_sources: logs,
                dependencies: vec!["vise-core".to_string(), "vise-luau".to_string()],
                conflicts: Vec::new(),
                installed_at_utc: prev
                    .map(|p| p.installed_at_utc.clone())
                    .unwrap_or_else(|| now.to_string()),
                updated_at_utc: now.to_string(),
                source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                update_source: None,
                notes: Vec::new(),
            });
        }
    }

    // 3. PhoneKit (`phone-kit.asi` + `PhoneKit/` + `phone_kit_runtime.luau` + `scripts/phone_kit/{sdk,frames}`)
    if let Some((act_p, rel_p, dis_p, sz_p)) = probe_dot_disabled(paths, plugins_rel, "phone-kit.asi")
    {
        if !is_claimed(claimed, &rel_p) {
            claim(claimed, &rel_p);
            if let Some(ref d) = dis_p { claim(claimed, d); }
            let mut entries = vec![rel_p.clone()];
            let mut owned = vec![OwnedFile {
                rel_path: rel_p,
                root: FileRoot::Bin,
                role: FileRole::Binary,
                sha256_installed: None,
                size_bytes: sz_p,
                toggle_mode: ToggleMode::DotDisabled,
                preserve_on_uninstall: false,
                disabled_rel_path: dis_p,
            }];
            let mut active_cnt = usize::from(act_p);
            if let Some((act_s, rel_s, dis_s, sz_s)) =
                probe_dot_disabled(paths, scripts_rel, "phone_kit_runtime.luau")
            {
                claim(claimed, &rel_s);
                if let Some(ref d) = dis_s { claim(claimed, d); }
                if act_s { active_cnt += 1; }
                entries.push(rel_s.clone());
                owned.push(OwnedFile {
                    rel_path: rel_s,
                    root: FileRoot::Bin,
                    role: FileRole::Script,
                    sha256_installed: None,
                    size_bytes: sz_s,
                    toggle_mode: ToggleMode::DotDisabled,
                    preserve_on_uninstall: false,
                    disabled_rel_path: dis_s,
                });
            }
            collect_subdir_files(paths, &format!("{plugins_rel}/PhoneKit"), FileRole::Binary, false, claimed, &mut owned);
            collect_subdir_files(paths, &format!("{scripts_rel}/phone_kit/sdk"), FileRole::Asset, false, claimed, &mut owned);
            collect_subdir_files(paths, &format!("{scripts_rel}/phone_kit/frames"), FileRole::Asset, false, claimed, &mut owned);

            let mut logs = vec!["bin/vise.log".to_string()];
            if paths.bin_dir().join("phone_kit_host.log").is_file() {
                logs.push("bin/phone_kit_host.log".to_string());
            }
            let prev = existing.get("phone-kit");
            mods.push(ModRecord {
                id: "phone-kit".to_string(),
                display_name: "PhoneKit Web App Host".to_string(),
                version: None,
                author: None,
                description: Some("WebView2 in-game iFruit phone app runtime (`phone-kit-host.exe` + Luau bridge).".to_string()),
                origin: ModOrigin::Discovered,
                loader_kind: LoaderKind::MultiLayerBundle,
                enabled: active_cnt > 0,
                protected: false,
                has_external_game_files: false,
                entry_points: entries,
                owned_files: owned,
                config_files: Vec::new(),
                log_sources: logs,
                dependencies: vec!["vise-core".to_string(), "vise-luau".to_string()],
                conflicts: Vec::new(),
                installed_at_utc: prev
                    .map(|p| p.installed_at_utc.clone())
                    .unwrap_or_else(|| now.to_string()),
                updated_at_utc: now.to_string(),
                source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                update_source: None,
                notes: Vec::new(),
            });
        }
    }

    // 4. Leonida Estates (`leonida-coffre.asi` + `leonida_estates.luau` + `scripts/lib/leonida_*` + `scripts/phone_kit/apps/leonida/`)
    {
        let mut entries = Vec::new();
        let mut owned = Vec::new();
        let mut active_cnt = 0usize;
        if let Some((act, rel, dis, sz)) = probe_dot_disabled(paths, plugins_rel, "leonida-coffre.asi") {
            if !is_claimed(claimed, &rel) {
                claim(claimed, &rel);
                if let Some(ref d) = dis { claim(claimed, d); }
                if act { active_cnt += 1; }
                entries.push(rel.clone());
                owned.push(OwnedFile {
                    rel_path: rel,
                    root: FileRoot::Bin,
                    role: FileRole::Binary,
                    sha256_installed: None,
                    size_bytes: sz,
                    toggle_mode: ToggleMode::DotDisabled,
                    preserve_on_uninstall: false,
                    disabled_rel_path: dis,
                });
            }
        }
        if let Some((act, rel, dis, sz)) = probe_dot_disabled(paths, scripts_rel, "leonida_estates.luau") {
            if !is_claimed(claimed, &rel) {
                claim(claimed, &rel);
                if let Some(ref d) = dis { claim(claimed, d); }
                if act { active_cnt += 1; }
                entries.push(rel.clone());
                owned.push(OwnedFile {
                    rel_path: rel,
                    root: FileRoot::Bin,
                    role: FileRole::Script,
                    sha256_installed: None,
                    size_bytes: sz,
                    toggle_mode: ToggleMode::DotDisabled,
                    preserve_on_uninstall: false,
                    disabled_rel_path: dis,
                });
            }
        }
        if !owned.is_empty() {
            let lib_dir = paths.bin_dir().join(format!("{scripts_rel}\\lib"));
            if let Ok(rd) = std::fs::read_dir(&lib_dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_file() {
                        let name = e.file_name().to_string_lossy().to_string();
                        if name.to_ascii_lowercase().starts_with("leonida_") {
                            let rel = format!("{scripts_rel}/lib/{name}");
                            if !is_claimed(claimed, &rel) {
                                claim(claimed, &rel);
                                owned.push(OwnedFile {
                                    rel_path: rel,
                                    root: FileRoot::Bin,
                                    role: if name.ends_with(".luau") { FileRole::Lib } else { FileRole::Asset },
                                    sha256_installed: None,
                                    size_bytes: file_size_or_zero(&p),
                                    toggle_mode: ToggleMode::Stay,
                                    preserve_on_uninstall: false,
                                    disabled_rel_path: None,
                                });
                            }
                        }
                    }
                }
            }
            collect_subdir_files(
                paths,
                &format!("{scripts_rel}/phone_kit/apps/leonida"),
                FileRole::Asset,
                false,
                claimed,
                &mut owned,
            );
            let prev = existing.get("leonida-estates");
            mods.push(ModRecord {
                id: "leonida-estates".to_string(),
                display_name: "Leonida Estates (Warehouses & Phone App)".to_string(),
                version: None,
                author: None,
                description: Some("Buyable warehouses, grow ops, and PhoneKit companion app.".to_string()),
                origin: ModOrigin::Discovered,
                loader_kind: LoaderKind::MultiLayerBundle,
                enabled: active_cnt > 0,
                protected: false,
                has_external_game_files: false,
                entry_points: entries,
                owned_files: owned,
                config_files: Vec::new(),
                log_sources: vec!["bin/vise.log".to_string()],
                dependencies: vec![
                    "vise-core".to_string(),
                    "vise-luau".to_string(),
                    "phone-kit".to_string(),
                ],
                conflicts: Vec::new(),
                installed_at_utc: prev
                    .map(|p| p.installed_at_utc.clone())
                    .unwrap_or_else(|| now.to_string()),
                updated_at_utc: now.to_string(),
                source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                update_source: None,
                notes: Vec::new(),
            });
        }
    }

    // 5. Bank Heist Mod (`bhm-alarm-guard.asi` + `bhm.luau` + `bhm_images/` + `bhm_sounds/` + `.data/bhm.json`)
    {
        let mut entries = Vec::new();
        let mut owned = Vec::new();
        let mut active_cnt = 0usize;
        if let Some((act, rel, dis, sz)) = probe_dot_disabled(paths, plugins_rel, "bhm-alarm-guard.asi") {
            if !is_claimed(claimed, &rel) {
                claim(claimed, &rel);
                if let Some(ref d) = dis { claim(claimed, d); }
                if act { active_cnt += 1; }
                entries.push(rel.clone());
                owned.push(OwnedFile {
                    rel_path: rel,
                    root: FileRoot::Bin,
                    role: FileRole::Binary,
                    sha256_installed: None,
                    size_bytes: sz,
                    toggle_mode: ToggleMode::DotDisabled,
                    preserve_on_uninstall: false,
                    disabled_rel_path: dis,
                });
            }
        }
        if let Some((act, rel, dis, sz)) = probe_dot_disabled(paths, scripts_rel, "bhm.luau") {
            if !is_claimed(claimed, &rel) {
                claim(claimed, &rel);
                if let Some(ref d) = dis { claim(claimed, d); }
                if act { active_cnt += 1; }
                entries.push(rel.clone());
                owned.push(OwnedFile {
                    rel_path: rel,
                    root: FileRoot::Bin,
                    role: FileRole::Script,
                    sha256_installed: None,
                    size_bytes: sz,
                    toggle_mode: ToggleMode::DotDisabled,
                    preserve_on_uninstall: false,
                    disabled_rel_path: dis,
                });
            }
        }
        if !owned.is_empty() {
            collect_subdir_files(paths, &format!("{scripts_rel}/bhm_images"), FileRole::Asset, false, claimed, &mut owned);
            collect_subdir_files(paths, &format!("{scripts_rel}/bhm_sounds"), FileRole::Asset, false, claimed, &mut owned);
            let data_file = paths.bin_dir().join(format!("{scripts_rel}\\.data\\bhm.json"));
            if data_file.is_file() {
                let rel = format!("{scripts_rel}/.data/bhm.json");
                claim(claimed, &rel);
                owned.push(OwnedFile {
                    rel_path: rel,
                    root: FileRoot::Bin,
                    role: FileRole::Data,
                    sha256_installed: None,
                    size_bytes: file_size_or_zero(&data_file),
                    toggle_mode: ToggleMode::Stay,
                    preserve_on_uninstall: true,
                    disabled_rel_path: None,
                });
            }
            let mut logs = vec!["bin/vise.log".to_string()];
            if paths.bin_dir().join("bhm_alarm_guard.log").is_file() {
                logs.push("bin/bhm_alarm_guard.log".to_string());
            }
            let prev = existing.get("bank-heist-mod");
            mods.push(ModRecord {
                id: "bank-heist-mod".to_string(),
                display_name: "Bank Heist Mod (BHM)".to_string(),
                version: None,
                author: None,
                description: Some("Vault robbery script + native alarm guard plugin.".to_string()),
                origin: ModOrigin::Discovered,
                loader_kind: LoaderKind::MultiLayerBundle,
                enabled: active_cnt > 0,
                protected: false,
                has_external_game_files: false,
                entry_points: entries,
                owned_files: owned,
                config_files: Vec::new(),
                log_sources: logs,
                dependencies: vec!["vise-core".to_string(), "vise-luau".to_string()],
                conflicts: Vec::new(),
                installed_at_utc: prev
                    .map(|p| p.installed_at_utc.clone())
                    .unwrap_or_else(|| now.to_string()),
                updated_at_utc: now.to_string(),
                source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                update_source: None,
                notes: Vec::new(),
            });
        }
    }

    // 6. Karma Control (`karma_control.asi` + `karma.ini` + `karma_adjust.luau`)
    if let Some((act_p, rel_p, dis_p, sz_p)) = probe_dot_disabled(paths, plugins_rel, "karma_control.asi") {
        if !is_claimed(claimed, &rel_p) {
            claim(claimed, &rel_p);
            if let Some(ref d) = dis_p { claim(claimed, d); }
            let mut entries = vec![rel_p.clone()];
            let mut owned = vec![OwnedFile {
                rel_path: rel_p,
                root: FileRoot::Bin,
                role: FileRole::Binary,
                sha256_installed: None,
                size_bytes: sz_p,
                toggle_mode: ToggleMode::DotDisabled,
                preserve_on_uninstall: false,
                disabled_rel_path: dis_p,
            }];
            let mut active_cnt = usize::from(act_p);
            if let Some((act_s, rel_s, dis_s, sz_s)) =
                probe_dot_disabled(paths, scripts_rel, "karma_adjust.luau")
            {
                claim(claimed, &rel_s);
                if let Some(ref d) = dis_s { claim(claimed, d); }
                if act_s { active_cnt += 1; }
                entries.push(rel_s.clone());
                owned.push(OwnedFile {
                    rel_path: rel_s,
                    root: FileRoot::Bin,
                    role: FileRole::Script,
                    sha256_installed: None,
                    size_bytes: sz_s,
                    toggle_mode: ToggleMode::DotDisabled,
                    preserve_on_uninstall: false,
                    disabled_rel_path: dis_s,
                });
            }
            let mut configs = Vec::new();
            let ini_rel = format!("{plugins_rel}/karma.ini");
            let ini_abs = paths.bin_dir().join(ini_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
            if ini_abs.is_file() {
                claim(claimed, &ini_rel);
                configs.push(ModConfigRef {
                    path: format!("bin/{ini_rel}"),
                    label: "Karma Multipliers (karma.ini)".to_string(),
                    format: ModConfigFormat::Ini,
                    hot_reload: true,
                    has_hotkeys: false,
                });
                owned.push(OwnedFile {
                    rel_path: ini_rel,
                    root: FileRoot::Bin,
                    role: FileRole::Config,
                    sha256_installed: None,
                    size_bytes: file_size_or_zero(&ini_abs),
                    toggle_mode: ToggleMode::Stay,
                    preserve_on_uninstall: true,
                    disabled_rel_path: None,
                });
            }
            let mut logs = vec!["bin/vise.log".to_string()];
            if paths.bin_dir().join(format!("{plugins_rel}\\karma_control.log")).is_file() {
                logs.push(format!("bin/{plugins_rel}/karma_control.log"));
            }
            let prev = existing.get("karma-control");
            mods.push(ModRecord {
                id: "karma-control".to_string(),
                display_name: "Karma Control".to_string(),
                version: None,
                author: None,
                description: Some("Karma multiplier plugin + VISE menu score adjuster script.".to_string()),
                origin: ModOrigin::Discovered,
                loader_kind: LoaderKind::MultiLayerBundle,
                enabled: active_cnt > 0,
                protected: false,
                has_external_game_files: false,
                entry_points: entries,
                owned_files: owned,
                config_files: configs,
                log_sources: logs,
                dependencies: vec!["vise-core".to_string(), "vise-luau".to_string()],
                conflicts: Vec::new(),
                installed_at_utc: prev
                    .map(|p| p.installed_at_utc.clone())
                    .unwrap_or_else(|| now.to_string()),
                updated_at_utc: now.to_string(),
                source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                update_source: None,
                notes: Vec::new(),
            });
        }
    }

    // 7. ViceDealerships (`plugins/ViceDealerships.asi` + `mods/ViceDealerships_stands.ini`)
    if let Some((act, rel, dis, sz)) = probe_dot_disabled(paths, plugins_rel, "ViceDealerships.asi") {
        if !is_claimed(claimed, &rel) {
            claim(claimed, &rel);
            if let Some(ref d) = dis { claim(claimed, d); }
            let mut owned = vec![OwnedFile {
                rel_path: rel.clone(),
                root: FileRoot::Bin,
                role: FileRole::Binary,
                sha256_installed: None,
                size_bytes: sz,
                toggle_mode: ToggleMode::DotDisabled,
                preserve_on_uninstall: false,
                disabled_rel_path: dis,
            }];
            let stands = paths.bin_mods_dir().join("ViceDealerships_stands.ini");
            if stands.is_file() {
                claim(claimed, "mods/ViceDealerships_stands.ini");
                owned.push(OwnedFile {
                    rel_path: "mods/ViceDealerships_stands.ini".to_string(),
                    root: FileRoot::Bin,
                    role: FileRole::Data,
                    sha256_installed: None,
                    size_bytes: file_size_or_zero(&stands),
                    toggle_mode: ToggleMode::Stay,
                    preserve_on_uninstall: true,
                    disabled_rel_path: None,
                });
            }
            let mut logs = vec!["bin/vise.log".to_string()];
            if paths.bin_mods_dir().join("ViceDealerships_debug.log").is_file() {
                logs.push("bin/mods/ViceDealerships_debug.log".to_string());
            }
            let prev = existing.get("vice-dealerships");
            mods.push(ModRecord {
                id: "vice-dealerships".to_string(),
                display_name: "Vice Dealerships".to_string(),
                version: None,
                author: None,
                description: Some("Vehicle dealership plugin with cross-directory stands config in bin/mods/.".to_string()),
                origin: ModOrigin::Discovered,
                loader_kind: LoaderKind::MultiLayerBundle,
                enabled: act,
                protected: false,
                has_external_game_files: false,
                entry_points: vec![rel],
                owned_files: owned,
                config_files: Vec::new(),
                log_sources: logs,
                dependencies: vec!["vise-core".to_string()],
                conflicts: Vec::new(),
                installed_at_utc: prev.map(|p| p.installed_at_utc.clone()).unwrap_or_else(|| now.to_string()),
                updated_at_utc: now.to_string(),
                source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                update_source: None,
                notes: Vec::new(),
            });
        }
    }

    // 8. TrueKeys (`mods/truekeys.dll` + `bin/truekeys.ini` + `bin/input_icons_truekeys.gfx`)
    if let Some((act, rel, dis, sz)) = probe_dot_disabled(paths, "mods", "truekeys.dll") {
        if !is_claimed(claimed, &rel) {
            claim(claimed, &rel);
            if let Some(ref d) = dis { claim(claimed, d); }
            let mut owned = vec![OwnedFile {
                rel_path: rel.clone(),
                root: FileRoot::Bin,
                role: FileRole::Binary,
                sha256_installed: None,
                size_bytes: sz,
                toggle_mode: ToggleMode::DotDisabled,
                preserve_on_uninstall: false,
                disabled_rel_path: dis,
            }];
            let mut configs = Vec::new();
            if paths.bin_truekeys_ini().is_file() {
                claim(claimed, "truekeys.ini");
                configs.push(ModConfigRef {
                    path: "bin/truekeys.ini".to_string(),
                    label: "TrueKeys Bindings (Edit in Controls Lab)".to_string(),
                    format: ModConfigFormat::Ini,
                    hot_reload: true,
                    has_hotkeys: true,
                });
                owned.push(OwnedFile {
                    rel_path: "truekeys.ini".to_string(),
                    root: FileRoot::Bin,
                    role: FileRole::Config,
                    sha256_installed: None,
                    size_bytes: file_size_or_zero(&paths.bin_truekeys_ini()),
                    toggle_mode: ToggleMode::Stay,
                    preserve_on_uninstall: true,
                    disabled_rel_path: None,
                });
            }
            let gfx = paths.bin_dir().join("input_icons_truekeys.gfx");
            if gfx.is_file() {
                claim(claimed, "input_icons_truekeys.gfx");
                owned.push(OwnedFile {
                    rel_path: "input_icons_truekeys.gfx".to_string(),
                    root: FileRoot::Bin,
                    role: FileRole::Gfx,
                    sha256_installed: None,
                    size_bytes: file_size_or_zero(&gfx),
                    toggle_mode: ToggleMode::Stay,
                    preserve_on_uninstall: false,
                    disabled_rel_path: None,
                });
            }
            let prev = existing.get("truekeys");
            mods.push(ModRecord {
                id: "truekeys".to_string(),
                display_name: "TrueKeys (Native KBM & Prompts)".to_string(),
                version: None,
                author: None,
                description: Some("Direct RAGE keyboard/mouse input & Scaleform icon pack. Disabling prompts to re-enable bindings.ini.".to_string()),
                origin: ModOrigin::Discovered,
                loader_kind: LoaderKind::MultiLayerBundle,
                enabled: act,
                protected: false,
                has_external_game_files: false,
                entry_points: vec![rel],
                owned_files: owned,
                config_files: configs,
                log_sources: vec!["bin/truekeys-status.txt".to_string()],
                dependencies: Vec::new(),
                conflicts: Vec::new(),
                installed_at_utc: prev.map(|p| p.installed_at_utc.clone()).unwrap_or_else(|| now.to_string()),
                updated_at_utc: now.to_string(),
                source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                update_source: None,
                notes: vec!["Controls Lab owns full 2-tier keybinding editing for bin/truekeys.ini.".to_string()],
            });
        }
    }

    // 9. Kerosene Trainer (`plugins/Kerosene.asi` + `plugins/Kerosene/`)
    if let Some((act, rel, dis, sz)) = probe_dot_disabled(paths, plugins_rel, "Kerosene.asi") {
        if !is_claimed(claimed, &rel) {
            claim(claimed, &rel);
            if let Some(ref d) = dis { claim(claimed, d); }
            let mut owned = vec![OwnedFile {
                rel_path: rel.clone(),
                root: FileRoot::Bin,
                role: FileRole::Binary,
                sha256_installed: None,
                size_bytes: sz,
                toggle_mode: ToggleMode::DotDisabled,
                preserve_on_uninstall: false,
                disabled_rel_path: dis,
            }];
            collect_subdir_files(paths, &format!("{plugins_rel}/Kerosene"), FileRole::Asset, true, claimed, &mut owned);
            let mut configs = Vec::new();
            let k_ini = paths.bin_dir().join(format!("{plugins_rel}\\Kerosene\\settings.ini"));
            if k_ini.is_file() {
                configs.push(ModConfigRef {
                    path: format!("bin/{plugins_rel}/Kerosene/settings.ini"),
                    label: "Kerosene Settings (Game Closed Only)".to_string(),
                    format: ModConfigFormat::Ini,
                    hot_reload: false,
                    has_hotkeys: true,
                });
            }
            let prev = existing.get("kerosene");
            mods.push(ModRecord {
                id: "kerosene".to_string(),
                display_name: "Kerosene Trainer".to_string(),
                version: None,
                author: None,
                description: Some("Full in-game trainer (F4), themes, bodyshape, and workshop addon host.".to_string()),
                origin: ModOrigin::Discovered,
                loader_kind: LoaderKind::VisePlugin,
                enabled: act,
                protected: false,
                has_external_game_files: false,
                entry_points: vec![rel],
                owned_files: owned,
                config_files: configs,
                log_sources: vec!["bin/vise.log".to_string()],
                dependencies: vec!["vise-core".to_string()],
                conflicts: Vec::new(),
                installed_at_utc: prev.map(|p| p.installed_at_utc.clone()).unwrap_or_else(|| now.to_string()),
                updated_at_utc: now.to_string(),
                source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                update_source: None,
                notes: Vec::new(),
            });
        }
    }

    // 10. Homestead (`mods/homestead.dll` + `mods/Homestead/`)
    if let Some((act, rel, dis, sz)) = probe_dot_disabled(paths, "mods", "homestead.dll") {
        if !is_claimed(claimed, &rel) {
            claim(claimed, &rel);
            if let Some(ref d) = dis { claim(claimed, d); }
            let mut owned = vec![OwnedFile {
                rel_path: rel.clone(),
                root: FileRoot::Bin,
                role: FileRole::Binary,
                sha256_installed: None,
                size_bytes: sz,
                toggle_mode: ToggleMode::DotDisabled,
                preserve_on_uninstall: false,
                disabled_rel_path: dis,
            }];
            collect_subdir_files(paths, "mods/Homestead", FileRole::Asset, true, claimed, &mut owned);
            let mut logs = Vec::new();
            if paths.bin_mods_dir().join("Homestead").join("homestead.log").is_file() {
                logs.push("bin/mods/Homestead/homestead.log".to_string());
            }
            let prev = existing.get("homestead");
            mods.push(ModRecord {
                id: "homestead".to_string(),
                display_name: "Homestead (Properties & Furnishings)".to_string(),
                version: None,
                author: None,
                description: Some("Buyable properties, interior presets, pets, and parking bays.".to_string()),
                origin: ModOrigin::Discovered,
                loader_kind: LoaderKind::HustlerNative,
                enabled: act,
                protected: false,
                has_external_game_files: false,
                entry_points: vec![rel],
                owned_files: owned,
                config_files: Vec::new(),
                log_sources: logs,
                dependencies: Vec::new(),
                conflicts: Vec::new(),
                installed_at_utc: prev.map(|p| p.installed_at_utc.clone()).unwrap_or_else(|| now.to_string()),
                updated_at_utc: now.to_string(),
                source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                update_source: None,
                notes: Vec::new(),
            });
        }
    }

    // 11. AutoIndicators, ImmersiveLights, NativeQuit (plugins with dedicated asset/config subdirs)
    for (id, display, asi, subdir, ini_sub, hot, desc) in [
        (
            "auto-indicators",
            "AutoIndicators (GPS Turn Signals)",
            "AutoIndicators.asi",
            "AutoIndicators",
            "AutoIndicators/AutoIndicators.ini",
            true,
            "Automatic GPS turn signals (Ctrl+Shift+I).",
        ),
        (
            "immersive-lights",
            "ImmersiveLights (Brake Lights)",
            "ImmersiveLights.asi",
            "ImmersiveLights",
            "ImmersiveLights/ImmersiveLights.ini",
            true,
            "Keeps brake lights illuminated while stopped (Ctrl+Shift+L).",
        ),
        (
            "native-quit",
            "NativeQuit (Pause Menu Exit)",
            "NativeQuit.asi",
            "NativeSeries",
            "NativeQuit.ini",
            false,
            "Adds native Quit Game / Save & Quit option to Pause Menu.",
        ),
    ] {
        if let Some((act, rel, dis, sz)) = probe_dot_disabled(paths, plugins_rel, asi) {
            if !is_claimed(claimed, &rel) {
                claim(claimed, &rel);
                if let Some(ref d) = dis { claim(claimed, d); }
                let mut owned = vec![OwnedFile {
                    rel_path: rel.clone(),
                    root: FileRoot::Bin,
                    role: FileRole::Binary,
                    sha256_installed: None,
                    size_bytes: sz,
                    toggle_mode: ToggleMode::DotDisabled,
                    preserve_on_uninstall: false,
                    disabled_rel_path: dis,
                }];
                collect_subdir_files(paths, &format!("{plugins_rel}/{subdir}"), FileRole::Asset, true, claimed, &mut owned);
                let mut configs = Vec::new();
                let ini_rel = format!("{plugins_rel}/{ini_sub}");
                let ini_abs = paths.bin_dir().join(ini_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
                if ini_abs.is_file() {
                    claim(claimed, &ini_rel);
                    configs.push(ModConfigRef {
                        path: format!("bin/{ini_rel}"),
                        label: format!("{display} Config"),
                        format: ModConfigFormat::Ini,
                        hot_reload: hot,
                        has_hotkeys: false,
                    });
                    if !owned.iter().any(|f| f.rel_path.eq_ignore_ascii_case(&ini_rel)) {
                        owned.push(OwnedFile {
                            rel_path: ini_rel,
                            root: FileRoot::Bin,
                            role: FileRole::Config,
                            sha256_installed: None,
                            size_bytes: file_size_or_zero(&ini_abs),
                            toggle_mode: ToggleMode::Stay,
                            preserve_on_uninstall: true,
                            disabled_rel_path: None,
                        });
                    }
                }
                let mut logs = vec!["bin/vise.log".to_string()];
                if id == "native-quit"
                    && paths.bin_dir().join(format!("{plugins_rel}\\NativeQuit.log")).is_file()
                {
                    logs.push(format!("bin/{plugins_rel}/NativeQuit.log"));
                }
                let prev = existing.get(id);
                mods.push(ModRecord {
                    id: id.to_string(),
                    display_name: display.to_string(),
                    version: None,
                    author: None,
                    description: Some(desc.to_string()),
                    origin: ModOrigin::Discovered,
                    loader_kind: LoaderKind::VisePlugin,
                    enabled: act,
                    protected: false,
                    has_external_game_files: false,
                    entry_points: vec![rel],
                    owned_files: owned,
                    config_files: configs,
                    log_sources: logs,
                    dependencies: vec!["vise-core".to_string()],
                    conflicts: Vec::new(),
                    installed_at_utc: prev.map(|p| p.installed_at_utc.clone()).unwrap_or_else(|| now.to_string()),
                    updated_at_utc: now.to_string(),
                    source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                    update_source: None,
                    notes: Vec::new(),
                });
            }
        }
    }

    // 12. Scripts with companion asset directories or inline config (`helpme`, `tallaloko`, `love-lock`, `nofilter`)
    for (id, display, script, asset_sub, desc) in [
        ("helpme", "HelpMe (911 Phone App)", "helpme.luau", Some("helpme"), "911 emergency dispatch & tow truck phone app."),
        ("tallaloko-resort-membership", "Tallaloko Resort Membership", "tallaloko_resort_membership.luau", Some("tallaloko"), "Buyable resort membership with voiced greetings."),
        ("love-lock", "Love Lock", "love-lock.luau", None, "Relationship lock & UI overlay."),
        ("nofilter", "No Filter (Screen Filter Removal)", "nofilter.luau", None, "Removes vignette, colour tint, grain, lens effects, or heat haze (inline Luau config)."),
    ] {
        if let Some((act, rel, dis, sz)) = probe_dot_disabled(paths, scripts_rel, script) {
            if !is_claimed(claimed, &rel) {
                claim(claimed, &rel);
                if let Some(ref d) = dis { claim(claimed, d); }
                let mut owned = vec![OwnedFile {
                    rel_path: rel.clone(),
                    root: FileRoot::Bin,
                    role: FileRole::Script,
                    sha256_installed: None,
                    size_bytes: sz,
                    toggle_mode: ToggleMode::DotDisabled,
                    preserve_on_uninstall: false,
                    disabled_rel_path: dis,
                }];
                if let Some(sub) = asset_sub {
                    collect_subdir_files(paths, &format!("{scripts_rel}/{sub}"), FileRole::Asset, false, claimed, &mut owned);
                }
                if id == "love-lock" {
                    let sdir = paths.bin_dir().join(scripts_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
                    if let Ok(rd) = std::fs::read_dir(&sdir) {
                        for e in rd.flatten() {
                            let name = e.file_name().to_string_lossy().to_string();
                            if name.to_ascii_lowercase().starts_with("love-lock-ui") && e.path().is_file() {
                                let asset_rel = format!("{scripts_rel}/{name}");
                                claim(claimed, &asset_rel);
                                owned.push(OwnedFile {
                                    rel_path: asset_rel,
                                    root: FileRoot::Bin,
                                    role: FileRole::Asset,
                                    sha256_installed: None,
                                    size_bytes: file_size_or_zero(&e.path()),
                                    toggle_mode: ToggleMode::Stay,
                                    preserve_on_uninstall: false,
                                    disabled_rel_path: None,
                                });
                            }
                        }
                    }
                }
                let mut configs = Vec::new();
                if id == "nofilter" {
                    configs.push(ModConfigRef {
                        path: format!("bin/{rel}"),
                        label: "No Filter Settings (nofilter.luau)".to_string(),
                        format: ModConfigFormat::LuauSettings,
                        hot_reload: true,
                        has_hotkeys: true,
                    });
                }
                let prev = existing.get(id);
                mods.push(ModRecord {
                    id: id.to_string(),
                    display_name: display.to_string(),
                    version: None,
                    author: None,
                    description: Some(desc.to_string()),
                    origin: ModOrigin::Discovered,
                    loader_kind: LoaderKind::ViseLuau,
                    enabled: act,
                    protected: false,
                    has_external_game_files: false,
                    entry_points: vec![rel],
                    owned_files: owned,
                    config_files: configs,
                    log_sources: vec!["bin/vise.log".to_string()],
                    dependencies: vec!["vise-core".to_string(), "vise-luau".to_string()],
                    conflicts: Vec::new(),
                    installed_at_utc: prev.map(|p| p.installed_at_utc.clone()).unwrap_or_else(|| now.to_string()),
                    updated_at_utc: now.to_string(),
                    source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                    update_source: None,
                    notes: Vec::new(),
                });
            }
        }
    }
}

fn discover_standalone_native_mods(
    paths: &LauncherPaths,
    now: &str,
    existing: &HashMap<String, ModRecord>,
    mods: &mut Vec<ModRecord>,
    claimed: &mut HashSet<String>,
) {
    let dirs = [
        (paths.bin_mods_dir(), false),
        (paths.bin_mods_dir().join(".disabled"), true),
    ];
    for (dir, is_dis) in dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if !p.is_file() {
                continue;
            }
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
            if !ext.eq_ignore_ascii_case("dll") && !ext.eq_ignore_ascii_case("asi") {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            let canonical = format!("mods/{name}");
            if is_claimed(claimed, &canonical) {
                continue;
            }
            claim(claimed, &canonical);
            let dis_rel = if is_dis {
                let d = format!("mods/.disabled/{name}");
                claim(claimed, &d);
                Some(d)
            } else {
                None
            };
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(&name);
            let id = sanitize_mod_id(stem);
            let mut owned = vec![OwnedFile {
                rel_path: canonical.clone(),
                root: FileRoot::Bin,
                role: FileRole::Binary,
                sha256_installed: None,
                size_bytes: file_size_or_zero(&p),
                toggle_mode: ToggleMode::DotDisabled,
                preserve_on_uninstall: false,
                disabled_rel_path: dis_rel,
            }];

            let mut configs = Vec::new();
            let ini_path = paths.bin_mods_dir().join(format!("{stem}.ini"));
            if ini_path.is_file() {
                let ini_rel = format!("mods/{stem}.ini");
                claim(claimed, &ini_rel);
                let hot = matches!(
                    stem.to_ascii_lowercase().as_str(),
                    "motels" | "rvcamp" | "mandy-voice"
                );
                configs.push(ModConfigRef {
                    path: format!("bin/{ini_rel}"),
                    label: format!("{stem}.ini"),
                    format: ModConfigFormat::Ini,
                    hot_reload: hot,
                    has_hotkeys: false,
                });
                owned.push(OwnedFile {
                    rel_path: ini_rel,
                    root: FileRoot::Bin,
                    role: FileRole::Config,
                    sha256_installed: None,
                    size_bytes: file_size_or_zero(&ini_path),
                    toggle_mode: ToggleMode::Stay,
                    preserve_on_uninstall: true,
                    disabled_rel_path: None,
                });
            }
            let mut logs = Vec::new();
            let log_path = paths.bin_mods_dir().join(format!("{stem}.log"));
            if log_path.is_file() {
                logs.push(format!("bin/mods/{stem}.log"));
            }

            let prev = existing.get(&id);
            mods.push(ModRecord {
                id: id.clone(),
                display_name: prettify_stem(stem),
                version: None,
                author: None,
                description: Some(format!("Hustler native mod (`bin/mods/{name}`).")),
                origin: ModOrigin::Discovered,
                loader_kind: LoaderKind::HustlerNative,
                enabled: !is_dis,
                protected: false,
                has_external_game_files: false,
                entry_points: vec![canonical],
                owned_files: owned,
                config_files: configs,
                log_sources: logs,
                dependencies: Vec::new(),
                conflicts: Vec::new(),
                installed_at_utc: prev.map(|x| x.installed_at_utc.clone()).unwrap_or_else(|| now.to_string()),
                updated_at_utc: now.to_string(),
                source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                update_source: None,
                notes: Vec::new(),
            });
        }
    }
}

fn discover_standalone_plugins(
    paths: &LauncherPaths,
    now: &str,
    plugins_rel: &str,
    existing: &HashMap<String, ModRecord>,
    mods: &mut Vec<ModRecord>,
    claimed: &mut HashSet<String>,
) {
    let base = paths.bin_dir().join(plugins_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    for (dir, is_dis) in [(base.clone(), false), (base.join(".disabled"), true)] {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if !p.is_file() {
                continue;
            }
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
            if !ext.eq_ignore_ascii_case("asi") {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            let canonical = format!("{plugins_rel}/{name}");
            if is_claimed(claimed, &canonical) {
                continue;
            }
            claim(claimed, &canonical);
            let dis_rel = if is_dis {
                let d = format!("{plugins_rel}/.disabled/{name}");
                claim(claimed, &d);
                Some(d)
            } else {
                None
            };
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(&name);
            let id = sanitize_mod_id(stem);
            let mut owned = vec![OwnedFile {
                rel_path: canonical.clone(),
                root: FileRoot::Bin,
                role: FileRole::Binary,
                sha256_installed: None,
                size_bytes: file_size_or_zero(&p),
                toggle_mode: ToggleMode::DotDisabled,
                preserve_on_uninstall: false,
                disabled_rel_path: dis_rel,
            }];

            let mut configs = Vec::new();
            let ini_path = base.join(format!("{stem}.ini"));
            let txt_path = base.join(format!("{stem}.txt"));
            if ini_path.is_file() {
                let ini_rel = format!("{plugins_rel}/{stem}.ini");
                claim(claimed, &ini_rel);
                let low_stem = stem.to_ascii_lowercase();
                configs.push(ModConfigRef {
                    path: format!("bin/{ini_rel}"),
                    label: format!("{stem}.ini"),
                    format: ModConfigFormat::Ini,
                    hot_reload: low_stem == "gunecho",
                    has_hotkeys: low_stem == "drivingoverhaul",
                });
                owned.push(OwnedFile {
                    rel_path: ini_rel,
                    root: FileRoot::Bin,
                    role: FileRole::Config,
                    sha256_installed: None,
                    size_bytes: file_size_or_zero(&ini_path),
                    toggle_mode: ToggleMode::Stay,
                    preserve_on_uninstall: true,
                    disabled_rel_path: None,
                });
            } else if txt_path.is_file() && stem.eq_ignore_ascii_case("trunk_outfits") {
                let txt_rel = format!("{plugins_rel}/{stem}.txt");
                claim(claimed, &txt_rel);
                configs.push(ModConfigRef {
                    path: format!("bin/{txt_rel}"),
                    label: "Extended Trunk Outfits (trunk_outfits.txt)".to_string(),
                    format: ModConfigFormat::KvTxt,
                    hot_reload: false,
                    has_hotkeys: false,
                });
                owned.push(OwnedFile {
                    rel_path: txt_rel,
                    root: FileRoot::Bin,
                    role: FileRole::Config,
                    sha256_installed: None,
                    size_bytes: file_size_or_zero(&txt_path),
                    toggle_mode: ToggleMode::Stay,
                    preserve_on_uninstall: true,
                    disabled_rel_path: None,
                });
            }

            let mut logs = vec!["bin/vise.log".to_string()];
            let log_path = base.join(format!("{stem}.log"));
            if log_path.is_file() {
                logs.push(format!("bin/{plugins_rel}/{stem}.log"));
            }

            let prev = existing.get(&id);
            mods.push(ModRecord {
                id: id.clone(),
                display_name: prettify_stem(stem),
                version: None,
                author: None,
                description: Some(format!("VISE / ViceHook plugin (`bin/{canonical}`).")),
                origin: ModOrigin::Discovered,
                loader_kind: LoaderKind::VisePlugin,
                enabled: !is_dis,
                protected: false,
                has_external_game_files: false,
                entry_points: vec![canonical],
                owned_files: owned,
                config_files: configs,
                log_sources: logs,
                dependencies: vec!["vise-core".to_string()],
                conflicts: Vec::new(),
                installed_at_utc: prev.map(|x| x.installed_at_utc.clone()).unwrap_or_else(|| now.to_string()),
                updated_at_utc: now.to_string(),
                source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                update_source: None,
                notes: Vec::new(),
            });
        }
    }
}

fn discover_standalone_scripts(
    paths: &LauncherPaths,
    now: &str,
    scripts_rel: &str,
    existing: &HashMap<String, ModRecord>,
    mods: &mut Vec<ModRecord>,
    claimed: &mut HashSet<String>,
) {
    let base = paths.bin_dir().join(scripts_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    for (dir, is_dis) in [(base.clone(), false), (base.join(".disabled"), true)] {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if !p.is_file() {
                continue;
            }
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
            if !ext.eq_ignore_ascii_case("luau") {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            let canonical = format!("{scripts_rel}/{name}");
            if is_claimed(claimed, &canonical) {
                continue;
            }
            claim(claimed, &canonical);
            let dis_rel = if is_dis {
                let d = format!("{scripts_rel}/.disabled/{name}");
                claim(claimed, &d);
                Some(d)
            } else {
                None
            };
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(&name);
            let id = sanitize_mod_id(stem);
            let prev = existing.get(&id);
            mods.push(ModRecord {
                id: id.clone(),
                display_name: prettify_stem(stem),
                version: None,
                author: None,
                description: Some(format!("VISE Luau script (`bin/{canonical}`).")),
                origin: ModOrigin::Discovered,
                loader_kind: LoaderKind::ViseLuau,
                enabled: !is_dis,
                protected: false,
                has_external_game_files: false,
                entry_points: vec![canonical.clone()],
                owned_files: vec![OwnedFile {
                    rel_path: canonical,
                    root: FileRoot::Bin,
                    role: FileRole::Script,
                    sha256_installed: None,
                    size_bytes: file_size_or_zero(&p),
                    toggle_mode: ToggleMode::DotDisabled,
                    preserve_on_uninstall: false,
                    disabled_rel_path: dis_rel,
                }],
                config_files: Vec::new(),
                log_sources: vec!["bin/vise.log".to_string()],
                dependencies: vec!["vise-core".to_string(), "vise-luau".to_string()],
                conflicts: Vec::new(),
                installed_at_utc: prev.map(|x| x.installed_at_utc.clone()).unwrap_or_else(|| now.to_string()),
                updated_at_utc: now.to_string(),
                source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                update_source: None,
                notes: Vec::new(),
            });
        }
    }
}

fn discover_standalone_stream_and_textures(
    paths: &LauncherPaths,
    now: &str,
    existing: &HashMap<String, ModRecord>,
    mods: &mut Vec<ModRecord>,
    claimed: &mut HashSet<String>,
) {
    // Active `bin/mods/stream/*`
    let stream_dir = paths.bin_mods_dir().join("stream");
    if stream_dir.is_dir() {
        for e in WalkDir::new(&stream_dir).into_iter().flatten() {
            if !e.file_type().is_file() {
                continue;
            }
            let ext = e
                .path()
                .extension()
                .and_then(|x| x.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if STREAM_IGNORED_EXTS.contains(&ext.as_str()) {
                continue;
            }
            let Ok(rel) = e.path().strip_prefix(paths.bin_dir()) else {
                continue;
            };
            let rel_posix = rel.to_string_lossy().replace('\\', "/");
            if is_claimed(claimed, &rel_posix) {
                continue;
            }
            claim(claimed, &rel_posix);
            let stem = e
                .path()
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("stream-asset");
            let id = format!("vfs-{}", sanitize_mod_id(stem));
            let prev = existing.get(&id);
            mods.push(ModRecord {
                id: id.clone(),
                display_name: format!("VFS Stream: {}", e.file_name().to_string_lossy()),
                version: None,
                author: None,
                description: Some("VISE Layer 2 streaming override (requires vise-vfs.asi).".to_string()),
                origin: ModOrigin::Discovered,
                loader_kind: LoaderKind::ViseVfs,
                enabled: true,
                protected: false,
                has_external_game_files: false,
                entry_points: vec![rel_posix.clone()],
                owned_files: vec![OwnedFile {
                    rel_path: rel_posix,
                    root: FileRoot::Bin,
                    role: FileRole::Asset,
                    sha256_installed: None,
                    size_bytes: file_size_or_zero(e.path()),
                    toggle_mode: ToggleMode::Quarantine,
                    preserve_on_uninstall: false,
                    disabled_rel_path: None,
                }],
                config_files: Vec::new(),
                log_sources: vec!["bin/vise.log".to_string()],
                dependencies: vec!["vise-core".to_string(), "vise-vfs".to_string()],
                conflicts: Vec::new(),
                installed_at_utc: prev.map(|x| x.installed_at_utc.clone()).unwrap_or_else(|| now.to_string()),
                updated_at_utc: now.to_string(),
                source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                update_source: None,
                notes: Vec::new(),
            });
        }
    }

    // Active `bin/mods/textures/*.dgtex`
    let tex_dir = paths.bin_mods_dir().join("textures");
    if tex_dir.is_dir() {
        for e in WalkDir::new(&tex_dir).into_iter().flatten() {
            if !e.file_type().is_file() {
                continue;
            }
            let ext = e.path().extension().and_then(|x| x.to_str()).unwrap_or("");
            if !ext.eq_ignore_ascii_case("dgtex") {
                continue;
            }
            let Ok(rel) = e.path().strip_prefix(paths.bin_dir()) else {
                continue;
            };
            let rel_posix = rel.to_string_lossy().replace('\\', "/");
            if is_claimed(claimed, &rel_posix) {
                continue;
            }
            claim(claimed, &rel_posix);
            let stem = e
                .path()
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("texture");
            let id = format!("tex-{}", sanitize_mod_id(stem));
            let prev = existing.get(&id);
            mods.push(ModRecord {
                id: id.clone(),
                display_name: format!("Texture: {}", e.file_name().to_string_lossy()),
                version: None,
                author: None,
                description: Some("VISE texture override (.dgtex, requires vise-textures.asi).".to_string()),
                origin: ModOrigin::Discovered,
                loader_kind: LoaderKind::ViseTexture,
                enabled: true,
                protected: false,
                has_external_game_files: false,
                entry_points: vec![rel_posix.clone()],
                owned_files: vec![OwnedFile {
                    rel_path: rel_posix,
                    root: FileRoot::Bin,
                    role: FileRole::Asset,
                    sha256_installed: None,
                    size_bytes: file_size_or_zero(e.path()),
                    toggle_mode: ToggleMode::Quarantine,
                    preserve_on_uninstall: false,
                    disabled_rel_path: None,
                }],
                config_files: Vec::new(),
                log_sources: vec!["bin/vise.log".to_string()],
                dependencies: vec!["vise-core".to_string(), "vise-textures".to_string()],
                conflicts: Vec::new(),
                installed_at_utc: prev.map(|x| x.installed_at_utc.clone()).unwrap_or_else(|| now.to_string()),
                updated_at_utc: now.to_string(),
                source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                update_source: None,
                notes: Vec::new(),
            });
        }
    }

    // Quarantined files in `.launcher/disabled-staging/<mod_id>/...` not yet owned by a registry record
    let staging = paths.disabled_staging_dir();
    if staging.is_dir() {
        let existing_ids: HashSet<String> = mods.iter().map(|m| m.id.to_ascii_lowercase()).collect();
        if let Ok(rd) = std::fs::read_dir(&staging) {
            for e in rd.flatten() {
                if !e.path().is_dir() {
                    continue;
                }
                let mid = e.file_name().to_string_lossy().to_string();
                if existing_ids.contains(&mid.to_ascii_lowercase()) {
                    continue;
                }
                let mut owned = Vec::new();
                for sub in WalkDir::new(e.path()).into_iter().flatten() {
                    if !sub.file_type().is_file() {
                        continue;
                    }
                    let Ok(rel) = sub.path().strip_prefix(e.path()) else {
                        continue;
                    };
                    let bin_rel = rel.to_string_lossy().replace('\\', "/");
                    let dis_rel = format!(".launcher/disabled-staging/{mid}/{bin_rel}");
                    let (role, _) = classify_bin_rel_role_and_toggle(&bin_rel.to_ascii_lowercase());
                    owned.push(OwnedFile {
                        rel_path: bin_rel,
                        root: FileRoot::Bin,
                        role,
                        sha256_installed: None,
                        size_bytes: file_size_or_zero(sub.path()),
                        toggle_mode: ToggleMode::Quarantine,
                        preserve_on_uninstall: false,
                        disabled_rel_path: Some(dis_rel),
                    });
                }
                if !owned.is_empty() {
                    let loader_kind = infer_loader_kind(&owned);
                    let prev = existing.get(&mid);
                    mods.push(ModRecord {
                        id: mid.clone(),
                        display_name: prev
                            .map(|p| p.display_name.clone())
                            .unwrap_or_else(|| prettify_stem(&mid)),
                        version: prev.and_then(|p| p.version.clone()),
                        author: prev.and_then(|p| p.author.clone()),
                        description: Some("Disabled quarantined mod files.".to_string()),
                        origin: ModOrigin::Discovered,
                        loader_kind,
                        enabled: false,
                        protected: false,
                        has_external_game_files: false,
                        entry_points: owned.iter().map(|f| f.rel_path.clone()).collect(),
                        owned_files: owned,
                        config_files: Vec::new(),
                        log_sources: vec!["bin/vise.log".to_string()],
                        dependencies: Vec::new(),
                        conflicts: Vec::new(),
                        installed_at_utc: prev.map(|x| x.installed_at_utc.clone()).unwrap_or_else(|| now.to_string()),
                        updated_at_utc: now.to_string(),
                        source: ModSource { kind: "discovered".to_string(), ..Default::default() },
                        update_source: None,
                        notes: Vec::new(),
                    });
                }
            }
        }
    }
}

pub fn classify_bin_rel_role_and_toggle(low: &str) -> (FileRole, ToggleMode) {
    if low.starts_with("mods/stream/") {
        return (FileRole::Asset, ToggleMode::Quarantine);
    }
    if low.starts_with("mods/textures/") {
        return (FileRole::Asset, ToggleMode::Quarantine);
    }
    if low.starts_with("mods/rpf/") {
        return (FileRole::Rpf, ToggleMode::Quarantine);
    }
    if low.starts_with("scripts/.data/") {
        return (FileRole::Data, ToggleMode::Stay);
    }
    if low.starts_with("scripts/lib/") {
        return (FileRole::Lib, ToggleMode::Stay);
    }
    if low.starts_with("packages/") {
        let role = if low.ends_with(".asi") || low.ends_with(".dll") {
            FileRole::Binary
        } else if low.ends_with(".luau") {
            FileRole::Script
        } else if low.ends_with("vise.mod.json") {
            FileRole::Manifest
        } else {
            FileRole::Asset
        };
        return (role, ToggleMode::DotDisabled);
    }
    let parts: Vec<&str> = low.split('/').collect();
    if parts.len() == 2 && parts[0] == "mods" && (low.ends_with(".dll") || low.ends_with(".asi")) {
        return (FileRole::Binary, ToggleMode::DotDisabled);
    }
    if parts.len() == 2 && parts[0] == "plugins" && low.ends_with(".asi") {
        return (FileRole::Binary, ToggleMode::DotDisabled);
    }
    if parts.len() == 2 && parts[0] == "scripts" && low.ends_with(".luau") {
        return (FileRole::Script, ToggleMode::DotDisabled);
    }
    if low.ends_with(".ini") || low.ends_with(".json") || low.ends_with(".toml") {
        return (FileRole::Config, ToggleMode::Stay);
    }
    if low.ends_with(".gfx") {
        return (FileRole::Gfx, ToggleMode::Stay);
    }
    if low.ends_with(".log") {
        return (FileRole::Log, ToggleMode::Stay);
    }
    (FileRole::Asset, ToggleMode::Stay)
}

pub fn infer_loader_kind(files: &[OwnedFile]) -> LoaderKind {
    let mut has_native = false;
    let mut has_plugin = false;
    let mut has_luau = false;
    let mut has_pkg = false;
    let mut has_vfs = false;
    let mut has_tex = false;

    for f in files {
        let low = f.rel_path.to_ascii_lowercase();
        if low.starts_with("packages/") {
            has_pkg = true;
        } else if low.starts_with("mods/stream/") {
            has_vfs = true;
        } else if low.starts_with("mods/textures/") {
            has_tex = true;
        } else if low.starts_with("mods/") && (low.ends_with(".dll") || low.ends_with(".asi")) {
            has_native = true;
        } else if low.starts_with("plugins/") && low.ends_with(".asi") {
            has_plugin = true;
        } else if low.starts_with("scripts/") && low.ends_with(".luau") && !low.starts_with("scripts/lib/") {
            has_luau = true;
        }
    }

    let layers = usize::from(has_native)
        + usize::from(has_plugin)
        + usize::from(has_luau)
        + usize::from(has_pkg)
        + usize::from(has_vfs)
        + usize::from(has_tex);

    if layers > 1 {
        LoaderKind::MultiLayerBundle
    } else if has_pkg {
        LoaderKind::VisePackage
    } else if has_native {
        LoaderKind::HustlerNative
    } else if has_plugin {
        LoaderKind::VisePlugin
    } else if has_luau {
        LoaderKind::ViseLuau
    } else if has_vfs {
        LoaderKind::ViseVfs
    } else if has_tex {
        LoaderKind::ViseTexture
    } else {
        LoaderKind::ConfigOnly
    }
}

fn prettify_stem(stem: &str) -> String {
    let spaced = stem.replace(['_', '-'], " ");
    let mut out = String::new();
    for (idx, word) in spaced.split_whitespace().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            if word.chars().any(|c| c.is_ascii_uppercase()) {
                out.push_str(word);
            } else {
                out.push(first.to_ascii_uppercase());
                out.push_str(chars.as_str());
            }
        }
    }
    if out.is_empty() {
        stem.to_string()
    } else {
        out
    }
}

/// Helper for `installer.rs` / `toggle.rs`: resolves if a required loader plugin (`vise-vfs`,
/// `vise-textures`, `vise-luau`, `vise-core`) is currently inactive on disk.
pub fn check_inactive_loaders_for_bin_paths(
    paths: &LauncherPaths,
    bin_rel_paths: &[String],
) -> Vec<serde_json::Value> {
    let mut need_vfs = false;
    let mut need_tex = false;
    let mut need_luau = false;
    let mut need_vise = false;

    for rel in bin_rel_paths {
        let low = rel.to_ascii_lowercase();
        if low.starts_with("mods/stream/") {
            need_vfs = true;
            need_vise = true;
        } else if low.starts_with("mods/textures/") && low.ends_with(".dgtex") {
            need_tex = true;
            need_vise = true;
        } else if (low.starts_with("scripts/") && low.ends_with(".luau") && !low.starts_with("scripts/lib/"))
            || (low.starts_with("packages/") && low.ends_with(".luau"))
        {
            need_luau = true;
            need_vise = true;
        } else if low.starts_with("plugins/") || low.starts_with("packages/") {
            need_vise = true;
        }
    }

    let mut warnings = Vec::new();
    let plugins_dir = paths.bin_plugins_dir();

    if need_vise && !paths.bin_xinput_dll().is_file() {
        warnings.push(serde_json::json!({
            "loader_id": "vise-core",
            "loader_name": "VISE Entry Proxy (xinput1_4.dll)",
            "reason": "bin/xinput1_4.dll is missing or paused (.off); VISE plugins/scripts will not load.",
            "can_auto_enable": false,
        }));
    }
    if need_vfs && !plugins_dir.join("vise-vfs.asi").is_file() {
        let can_enable = plugins_dir.join(".disabled").join("vise-vfs.asi").is_file();
        warnings.push(serde_json::json!({
            "loader_id": "vise-vfs",
            "loader_name": "VISE VFS (vise-vfs.asi)",
            "reason": "Streaming files in mods/stream/ require vise-vfs.asi, which is currently disabled.",
            "can_auto_enable": can_enable,
        }));
    }
    if need_tex && !plugins_dir.join("vise-textures.asi").is_file() {
        let can_enable = plugins_dir.join(".disabled").join("vise-textures.asi").is_file();
        warnings.push(serde_json::json!({
            "loader_id": "vise-textures",
            "loader_name": "VISE Textures (vise-textures.asi)",
            "reason": "Texture overrides (.dgtex) require vise-textures.asi, which is currently disabled.",
            "can_auto_enable": can_enable,
        }));
    }
    if need_luau && !plugins_dir.join("vise-luau.asi").is_file() {
        let can_enable = plugins_dir.join(".disabled").join("vise-luau.asi").is_file();
        warnings.push(serde_json::json!({
            "loader_id": "vise-luau",
            "loader_name": "VISE Luau Host (vise-luau.asi)",
            "reason": "Luau scripts (.luau) require vise-luau.asi, which is currently disabled.",
            "can_auto_enable": can_enable,
        }));
    }

    warnings
}

/// Detects clean installed local versions for real-world mods from embedded markers, manifests,
/// Luau script headers, and per-mod status/log files (strictly read-only).
fn detect_local_mod_version(mod_rec: &ModRecord, paths: &LauncherPaths) -> Option<String> {
    let id = mod_rec.id.to_ascii_lowercase();

    // 1. Kerosene: scan Kerosene.asi for `KEROSENE-VERSION:<ver>:` marker (or bundled_kerosene in vise-bundle.json)
    if id == "kerosene" {
        for cand in [
            paths.bin_plugins_dir().join("Kerosene.asi"),
            paths.bin_plugins_dir().join(".disabled").join("Kerosene.asi"),
        ] {
            if let Ok(bytes) = std::fs::read(&cand) {
                let needle = b"KEROSENE-VERSION:";
                if let Some(pos) = bytes.windows(needle.len()).position(|w| w == needle) {
                    let rest = &bytes[pos + needle.len()..];
                    if let Some(end) = rest.iter().position(|&b| b == b':' || b == 0) {
                        if let Ok(ver) = std::str::from_utf8(&rest[..end]) {
                            let clean = ver.trim();
                            if !clean.is_empty() && clean.len() <= 32 {
                                return Some(clean.to_string());
                            }
                        }
                    }
                }
            }
        }
        if let Ok(raw) = std::fs::read_to_string(paths.bin_vise_bundle()) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(v) = val
                    .get("bundled_kerosene")
                    .and_then(|k| k.get("version"))
                    .and_then(|v| v.as_str())
                {
                    let clean = v.trim().trim_start_matches(['v', 'V']);
                    if !clean.is_empty() {
                        return Some(clean.to_string());
                    }
                }
            }
        }
    }

    // 2. Homestead: first line of `bin/mods/Homestead/MANIFEST.txt` (`Homestead 0.3.1 | <sha>`)
    if id == "homestead" {
        let mf = paths.bin_mods_dir().join("Homestead").join("MANIFEST.txt");
        if let Ok(raw) = std::fs::read_to_string(&mf) {
            if let Some(first) = raw.lines().next() {
                if let Some(rest) = first.trim().strip_prefix("Homestead ") {
                    let tok = rest.split_whitespace().next().unwrap_or("").trim();
                    if tok.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                        return Some(tok.to_string());
                    }
                }
            }
        }
    }

    // 3. TrueKeys: `bin/truekeys-status.txt` (`version 0.6.2`)
    if id == "truekeys" {
        if let Ok(raw) = std::fs::read_to_string(paths.bin_truekeys_status()) {
            for line in raw.lines() {
                if let Some(ver) = line.trim().strip_prefix("version ") {
                    let v = ver.trim();
                    if !v.is_empty() {
                        return Some(v.to_string());
                    }
                }
            }
        }
    }

    // 4. Luau script headers (`local MOD_VERSION = "..."`, `local VERSION = "..."`, `-- Name v1.2.3`)
    for f in &mod_rec.owned_files {
        if f.root == FileRoot::Bin
            && f.rel_path.to_ascii_lowercase().ends_with(".luau")
            && !f.rel_path.to_ascii_lowercase().contains("/lib/")
        {
            if let Some(abs) = f.resolve_current_path(&mod_rec.id, paths) {
                if let Ok(raw) = std::fs::read_to_string(&abs) {
                    for line in raw.lines().take(35) {
                        let t = line.trim();
                        for key in ["local MOD_VERSION", "local VERSION"] {
                            if let Some(rest) = t.strip_prefix(key) {
                                if let Some((_, rhs)) = rest.split_once('=') {
                                    let cleaned = rhs
                                        .split("--")
                                        .next()
                                        .unwrap_or(rhs)
                                        .trim()
                                        .trim_matches(['"', '\''])
                                        .trim();
                                    if !cleaned.is_empty()
                                        && cleaned.chars().next().is_some_and(|c| c.is_ascii_digit())
                                    {
                                        return Some(cleaned.to_string());
                                    }
                                }
                            }
                        }
                        if t.starts_with("--") {
                            if let Some(v) = extract_version_token_from_line(t) {
                                return Some(v);
                            }
                        }
                    }
                }
            }
        }
    }

    // 5. Per-mod log files (`Motels 0.8.0`, `RV Camper 0.9.0`, `GunEcho 2.0`, `Extended Trunk Outfits 1.1.2`,
    // `Mandy's ReLove 1.4.1`, `NativeQuit` installed: v0.4.4, `district-logos 1.0.0`, `Persistent Makeup 1.0.0`, `mandy-voice 0.1.0-...`)
    for log_rel in &mod_rec.log_sources {
        if log_rel.eq_ignore_ascii_case("bin/vise.log") {
            continue;
        }
        let abs = paths.root().join(log_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        let Ok(raw) = std::fs::read_to_string(&abs) else {
            continue;
        };
        if id == "native-quit" {
            for line in raw.lines().rev().take(30) {
                if let Some(idx) = line.find("installed:") {
                    let v = line[idx + "installed:".len()..]
                        .trim()
                        .trim_end_matches(')')
                        .trim()
                        .trim_start_matches(['v', 'V']);
                    if !v.is_empty() && v.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                        return Some(v.to_string());
                    }
                }
                if let Some(idx) = line.find("up to date (") {
                    let rest = &line[idx + "up to date (".len()..];
                    let v = rest
                        .split([',', ')'])
                        .next()
                        .unwrap_or("")
                        .trim()
                        .trim_start_matches(['v', 'V']);
                    if !v.is_empty() && v.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                        return Some(v.to_string());
                    }
                }
            }
        }
        for line in raw.lines().take(8) {
            if let Some(v) = extract_version_token_from_line(line) {
                return Some(v);
            }
        }
    }

    None
}

fn extract_version_token_from_line(line: &str) -> Option<String> {
    // Skip dates like 2026-12-24 or timestamps 20:43:22 and game build 1.0.2.1
    for raw_tok in line.split_whitespace() {
        let tok = raw_tok.trim_matches(|c: char| matches!(c, ',' | ';' | ')' | '(' | '|' | ':' | ']'));
        let stripped = tok.strip_prefix('v').or_else(|| tok.strip_prefix('V')).unwrap_or(tok);
        if stripped.eq_ignore_ascii_case("1.0.2.1") || stripped.eq_ignore_ascii_case("0.5.0") && line.contains("VISE 0.5.0") {
            continue;
        }
        if stripped.contains(':') || stripped.contains('/') || stripped.len() > 28 {
            continue;
        }
        // Require at least `digit.digit` and reject 4-part game builds (`1.0.2.1`) or 4-digit years (`2026.x`)
        let mut dots = stripped.split('.');
        let Some(p0) = dots.next() else { continue };
        let Some(p1) = dots.next() else { continue };
        let p2 = dots.next();
        if dots.next().is_some() {
            continue;
        }
        if p0.is_empty()
            || p0.len() >= 4
            || !p0.chars().all(|c| c.is_ascii_digit())
            || p1.is_empty()
            || !p1.chars().next().is_some_and(|c| c.is_ascii_digit())
        {
            continue;
        }
        if let Some(third) = p2 {
            if third.is_empty() || !third.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                continue;
            }
        }
        if stripped
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        {
            return Some(stripped.to_string());
        }
    }
    None
}
