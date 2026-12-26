use crate::services::controls::bindings::{BindingsState, KbmArbitrationState};
use crate::services::controls::mod_hotkeys::{DRIVING_OVERHAUL_VK_KEYS, ModHotkeysState};
use crate::services::controls::truekeys::TrueKeysDoc;
use crate::services::controls::vk_map;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Serialize)]
pub struct ConflictSource {
    pub origin: String,
    pub section: String,
    pub action: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConflictItem {
    /// `"error" | "warning" | "info"`
    pub severity: String,
    pub key: String,
    pub context: String,
    pub message: String,
    pub suggestion: String,
    pub sources: Vec<ConflictSource>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConflictReport {
    pub error_count: usize,
    pub warning_count: usize,
    pub info_count: usize,
    pub items: Vec<ConflictItem>,
}

/// Computes the unified context-aware conflict matrix across TrueKeys, `bindings.ini`,
/// editable mod hotkeys, engine reserved keys, and hardcoded mod scripts.
pub fn analyze_conflicts(
    arbitration: &KbmArbitrationState,
    truekeys_doc: Option<&TrueKeysDoc>,
    bindings: &BindingsState,
    mod_hotkeys: &ModHotkeysState,
) -> ConflictReport {
    let mut items: Vec<ConflictItem> = Vec::new();

    // 1. 3-way KBM arbitration fatal collision
    if arbitration.active_engine == "conflict_both" {
        items.push(ConflictItem {
            severity: "error".into(),
            key: "KBM Engine".into(),
            context: "global".into(),
            message: "Both TrueKeys (`bin/mods/truekeys.dll`) and Hustler Built-In KBM (`bindings.ini Enabled = 1`) are active simultaneously.".into(),
            suggestion: "Use Switch KBM Engine to keep only one active before launching.".into(),
            sources: vec![
                ConflictSource { origin: "TrueKeys".into(), section: "bin/mods/truekeys.dll".into(), action: "Active KBM Hook".into() },
                ConflictSource { origin: "bindings.ini".into(), section: "global".into(), action: "Enabled = 1".into() },
            ],
        });
    }
    if arbitration.vise_mnk_status == "active_conflict" {
        items.push(ConflictItem {
            severity: "warning".into(),
            key: "KBM Engine".into(),
            context: "global".into(),
            message: "`bin/plugins/vise-mnk.ini` has `enabled = 1` alongside another active KBM engine.".into(),
            suggestion: "Disable `vise-mnk.ini` so `vise-mnk.asi` stays cleanly in Standby.".into(),
            sources: vec![
                ConflictSource { origin: "vise-mnk.asi".into(), section: "vise-mnk.ini".into(), action: "enabled = 1".into() },
            ],
        });
    }

    // Collect active global mod hotkeys: canonical_tk_key_upper -> Vec<ConflictSource>
    let mut global_mod_keys: BTreeMap<String, Vec<ConflictSource>> = BTreeMap::new();
    let mut add_global_key = |raw_key: &str, origin: &str, section: &str, action: &str| {
        if let Some(def) = vk_map::lookup_by_any_name(raw_key) {
            let k = def.truekeys_name.to_string();
            global_mod_keys
                .entry(k)
                .or_default()
                .push(ConflictSource {
                    origin: origin.into(),
                    section: section.into(),
                    action: action.into(),
                });
        }
    };

    // ViceHook
    if mod_hotkeys.vicehook.exists && mod_hotkeys.vicehook.reload_key != 0 {
        if let Some(def) = vk_map::lookup_by_vk(mod_hotkeys.vicehook.reload_key) {
            add_global_key(def.truekeys_name, "ViceHook", "ViceHook.ini [keys]", "reload_key");
        }
    }
    if let Some(ck) = mod_hotkeys.vicehook.console_key.filter(|&k| k != 0) {
        if let Some(def) = vk_map::lookup_by_vk(ck) {
            add_global_key(def.truekeys_name, "ViceHook", "ViceHook.ini [keys]", "console_key");
        }
    }

    // DrivingOverhaul
    if mod_hotkeys.driving_overhaul.exists {
        for &(k, label, _) in DRIVING_OVERHAUL_VK_KEYS {
            if let Some(&vk) = mod_hotkeys.driving_overhaul.keys.get(k) {
                if vk != 0 {
                    if let Some(def) = vk_map::lookup_by_vk(vk) {
                        add_global_key(
                            def.truekeys_name,
                            "DrivingOverhaul",
                            "DrivingOverhaul.ini",
                            label,
                        );
                    }
                }
            }
        }
    }

    // Kerosene
    if mod_hotkeys.kerosene.exists {
        for (k, val) in &mod_hotkeys.kerosene.hotkeys {
            let resolved = if val.eq_ignore_ascii_case("auto") {
                match k.as_str() {
                    "menu_key" => Some("F4"), // verified from bin/vise.log: larp (CNF) -> F4
                    _ => None,
                }
            } else if val.eq_ignore_ascii_case("none") || val.is_empty() {
                None
            } else {
                Some(val.as_str())
            };
            if let Some(rk) = resolved {
                add_global_key(rk, "Kerosene", "Kerosene/settings.ini", k);
            }
        }
        // Check Kerosene pad combo collision with ViceMenu (RB+Right)
        for (k, val) in &mod_hotkeys.kerosene.pad_combos {
            if val.eq_ignore_ascii_case("RB+Right") {
                items.push(ConflictItem {
                    severity: "warning".into(),
                    key: "RB+Right".into(),
                    context: "gamepad".into(),
                    message: format!("Kerosene `{k} = RB+Right` collides with ViceMenu's default pad combo."),
                    suggestion: "Use `RB+Left` (Kerosene default) or another 2-button combo.".into(),
                    sources: vec![
                        ConflictSource { origin: "Kerosene".into(), section: "settings.ini".into(), action: k.clone() },
                        ConflictSource { origin: "ViceMenu".into(), section: "hardcoded".into(), action: "Open Menu".into() },
                    ],
                });
            }
        }
    }

    // nofilter.luau
    if mod_hotkeys.nofilter.exists && !mod_hotkeys.nofilter.compare_key.is_empty() {
        add_global_key(
            &mod_hotkeys.nofilter.compare_key,
            "NoFilter",
            "bin/scripts/nofilter.luau",
            "compare_key",
        );
    }

    // Check cross-mod collisions on global hotkeys
    for (key, sources) in &global_mod_keys {
        if sources.len() > 1 {
            let names: Vec<String> = sources
                .iter()
                .map(|s| format!("{} ({})", s.origin, s.action))
                .collect();
            items.push(ConflictItem {
                severity: "error".into(),
                key: key.clone(),
                context: "mod_hotkeys".into(),
                message: format!("Multiple mod hotkeys share `{key}`: {}", names.join(" & ")),
                suggestion: format!("Rebind one of the mods away from `{key}`."),
                sources: sources.clone(),
            });
        }

        // Check against engine reserved F7/F9/F10 and Hustler F5/F6/F8
        if let Some(def) = vk_map::lookup_by_any_name(key) {
            let engine_conflict = match def.vk {
                0x76 => Some("Hustler First-Person Toggle (F7)"),
                0x78 => Some("Hustler Performance Overlay (F9)"),
                0x79 => Some("Hustler In-Game Settings Overlay (F10)"),
                0x77 if arbitration.truekeys_dll_active => Some("TrueKeys Timeline Recording (F8)"),
                0x7A if arbitration.truekeys_dll_active => Some("TrueKeys Context Dump (F11)"),
                0x74 if arbitration.bindings_enabled => Some("Hustler Force On-Foot Toggle (F5)"),
                0x75 if arbitration.bindings_enabled => Some("Hustler Cursor Unlock (F6)"),
                0x77 if arbitration.bindings_enabled => Some("Hustler Vehicle Auto-Center (F8)"),
                _ => None,
            };
            if let Some(eng) = engine_conflict {
                let mut all_sources = sources.clone();
                all_sources.push(ConflictSource {
                    origin: "Engine / Host".into(),
                    section: "reserved".into(),
                    action: eng.into(),
                });
                items.push(ConflictItem {
                    severity: "error".into(),
                    key: key.clone(),
                    context: "reserved".into(),
                    message: format!("Mod hotkey `{key}` collides with reserved `{eng}`."),
                    suggestion: format!("Rebind the mod hotkey away from `{key}`."),
                    sources: all_sources,
                });
            }
        }
    }

    // Read-only script conflicts (e.g. bhm.luau F9 if mapping_menu = true)
    for ro in &mod_hotkeys.read_only_hotkeys {
        if ro.active && ro.category == "mod_hardcoded" && ro.key.eq_ignore_ascii_case("F9") {
            items.push(ConflictItem {
                severity: "warning".into(),
                key: "F9".into(),
                context: "reserved".into(),
                message: format!("{} (`{}`) uses `F9`, which overlaps with Hustler's Performance Overlay.", ro.source, ro.file),
                suggestion: "Disable `mapping_menu` in `bhm.luau` when not actively mapping vaults.".into(),
                sources: vec![
                    ConflictSource { origin: ro.source.clone(), section: ro.file.clone(), action: ro.description.clone() },
                    ConflictSource { origin: "Hustler Engine".into(), section: "reserved".into(), action: "F9 Performance HUD".into() },
                ],
            });
        }
    }

    // 2. TrueKeys conflict analysis
    if let Some(doc) = truekeys_doc {
        if arbitration.truekeys_dll_active || arbitration.active_engine == "truekeys" {
            analyze_truekeys_conflicts(doc, &global_mod_keys, &mut items);
        }
    }

    // 3. Hustler bindings.ini conflict analysis (when enabled or explicitly active)
    if bindings.exists && bindings.enabled {
        analyze_bindings_conflicts(bindings, &global_mod_keys, &mut items);
    }

    let error_count = items.iter().filter(|i| i.severity == "error").count();
    let warning_count = items.iter().filter(|i| i.severity == "warning").count();
    let info_count = items.iter().filter(|i| i.severity == "info").count();

    ConflictReport {
        error_count,
        warning_count,
        info_count,
        items,
    }
}

fn analyze_truekeys_conflicts(
    doc: &TrueKeysDoc,
    global_mod_keys: &BTreeMap<String, Vec<ConflictSource>>,
    items: &mut Vec<ConflictItem>,
) {
    let sections = doc.section_views();
    let reserved_tk_vks: &[(u16, &str)] = &[
        (0x76, "Hustler First-Person Toggle (F7)"),
        (0x77, "TrueKeys Timeline Recording (F8)"),
        (0x78, "Hustler Performance Overlay (F9)"),
        (0x79, "Hustler Settings Overlay (F10)"),
        (0x7A, "TrueKeys Context Dump (F11)"),
    ];

    // Map section_name -> Vec<keys bound> for parent/layer shadow info
    let mut section_keys: HashMap<String, Vec<(String, String)>> = HashMap::new();

    for sec in &sections {
        if sec.name.eq_ignore_ascii_case("options")
            || sec.name.eq_ignore_ascii_case("mouse")
            || sec.name.eq_ignore_ascii_case("groups")
        {
            continue;
        }

        let is_native = sec.name.eq_ignore_ascii_case("native");
        let mut seen_keys_in_sec: HashMap<String, Vec<(usize, String)>> = HashMap::new();
        let mut seen_native_actions: HashMap<String, Vec<String>> = HashMap::new();

        for entry in &sec.entries {
            if entry.in_generated_block {
                continue;
            }
            let key_norm = entry.key.to_ascii_lowercase();
            section_keys
                .entry(sec.name.to_ascii_lowercase())
                .or_default()
                .push((entry.key.clone(), entry.value.clone()));

            // Synthetic F13..F23 used as LHS trigger outside [native] -> Error
            if !is_native && entry.is_synthetic_key {
                items.push(ConflictItem {
                    severity: "error".into(),
                    key: entry.key.clone(),
                    context: format!("[{}]", sec.name),
                    message: format!("Synthetic key `{}` cannot be used as a physical trigger in `[{}]`.", entry.key, sec.name),
                    suggestion: "Bind a physical key and point it to `key:F13..F23` on the right-hand side instead.".into(),
                    sources: vec![ConflictSource { origin: "TrueKeys".into(), section: format!("[{}]", sec.name), action: entry.value.clone() }],
                });
            }

            // Reserved engine/diagnostic keys bound as gameplay triggers -> Error
            if let Some(def) = vk_map::lookup_by_any_name(&entry.key) {
                if let Some((_, eng_desc)) = reserved_tk_vks.iter().find(|(vk, _)| *vk == def.vk) {
                    items.push(ConflictItem {
                        severity: "error".into(),
                        key: entry.key.clone(),
                        context: format!("[{}]", sec.name),
                        message: format!("TrueKeys `[{}] {}` collides with reserved `{eng_desc}`.", sec.name, entry.key),
                        suggestion: format!("Rebind away from `{}`.", entry.key),
                        sources: vec![
                            ConflictSource { origin: "TrueKeys".into(), section: format!("[{}]", sec.name), action: entry.value.clone() },
                            ConflictSource { origin: "Engine / Diagnostic".into(), section: "reserved".into(), action: (*eng_desc).into() },
                        ],
                    });
                }

                // Collision with active global mod hotkeys
                if let Some(mod_srcs) = global_mod_keys.get(def.truekeys_name) {
                    let mut srcs = vec![ConflictSource {
                        origin: "TrueKeys".into(),
                        section: format!("[{}]", sec.name),
                        action: entry.value.clone(),
                    }];
                    srcs.extend(mod_srcs.clone());
                    items.push(ConflictItem {
                        severity: "error".into(),
                        key: entry.key.clone(),
                        context: format!("[{}]", sec.name),
                        message: format!(
                            "TrueKeys `[{}] {}` collides with global mod hotkey ({}).",
                            sec.name,
                            entry.key,
                            mod_srcs
                                .iter()
                                .map(|s| format!("{} {}", s.origin, s.action))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        suggestion: "Rebind either the TrueKeys action or the mod hotkey.".into(),
                        sources: srcs,
                    });
                }
            }

            if is_native {
                // In [native], duplicate keys are LEGAL & additive, but duplicate ACTION tokens on DIFFERENT keys warrant a warning
                // (except SPECIAL_ABILITY intentionally paired on CapsLock + F14!).
                for tok in &entry.tokens {
                    let keys_for_act = seen_native_actions.entry(tok.clone()).or_default();
                    if !keys_for_act.iter().any(|k| k.eq_ignore_ascii_case(&entry.key)) {
                        keys_for_act.push(entry.key.clone());
                    }
                }
            } else {
                seen_keys_in_sec
                    .entry(key_norm)
                    .or_default()
                    .push((entry.line_index, entry.value.clone()));
            }
        }

        // Same-section duplicate keys (non-[native]) -> Warning
        if !is_native {
            for (_, occs) in seen_keys_in_sec {
                if occs.len() > 1 {
                    let key_label = sec
                        .entries
                        .iter()
                        .find(|e| e.line_index == occs[0].0)
                        .map(|e| e.key.clone())
                        .unwrap_or_default();
                    items.push(ConflictItem {
                        severity: "warning".into(),
                        key: key_label.clone(),
                        context: format!("[{}]", sec.name),
                        message: format!(
                            "Key `{key_label}` is defined {} times in `[{}]` — later line overrides earlier line.",
                            occs.len(),
                            sec.name
                        ),
                        suggestion: "Combine actions onto one line or move one binding to another key.".into(),
                        sources: occs
                            .iter()
                            .map(|(ln, val)| ConflictSource {
                                origin: "TrueKeys".into(),
                                section: format!("[{}] L{}", sec.name, ln + 1),
                                action: val.clone(),
                            })
                            .collect(),
                    });
                }
            }
        } else {
            for (action, keys) in seen_native_actions {
                if keys.len() > 1 {
                    // Intentional Focus Mode dual-key source (CapsLock + F14 = SPECIAL_ABILITY)
                    let is_focus_pair = action == "SPECIAL_ABILITY"
                        && keys.len() == 2
                        && keys.iter().any(|k| k.eq_ignore_ascii_case("F14"));
                    if !is_focus_pair {
                        items.push(ConflictItem {
                            severity: "warning".into(),
                            key: keys.join(" / "),
                            context: "[native]".into(),
                            message: format!(
                                "Native action `{action}` is bound to multiple keys in `[native]`: {}.",
                                keys.join(", ")
                            ),
                            suggestion: "TrueKeys allows one native key per action (use `key:<K>` aliases in state sections for extra keys).".into(),
                            sources: keys
                                .into_iter()
                                .map(|k| ConflictSource {
                                    origin: "TrueKeys".into(),
                                    section: "[native]".into(),
                                    action: format!("{k} = {action}"),
                                })
                                .collect(),
                        });
                    }
                }
            }
        }
    }

    // Informational badges for intentional layer shadows (e.g. [aim] shadowing [foot], [map] shadowing [menu])
    let layer_parents: &[(&str, &str)] = &[
        ("aim", "foot"),
        ("melee", "foot"),
        ("wheel", "foot"),
        ("radio", "vehicle"),
        ("talk", "vehicle"),
        ("map", "menu"),
    ];
    for &(layer, base) in layer_parents {
        let Some(layer_entries) = section_keys.get(layer) else { continue };
        let Some(base_entries) = section_keys.get(base) else { continue };
        for (lkey, lval) in layer_entries {
            if let Some((_, bval)) = base_entries
                .iter()
                .find(|(bk, _)| bk.eq_ignore_ascii_case(lkey))
            {
                items.push(ConflictItem {
                    severity: "info".into(),
                    key: lkey.clone(),
                    context: format!("[{layer}] -> [{base}]"),
                    message: format!("Layer `[{layer}]` overrides `[{base}]` key `{lkey}` while active."),
                    suggestion: "Intentional context layer behavior (not an error).".into(),
                    sources: vec![
                        ConflictSource { origin: "TrueKeys Layer".into(), section: format!("[{layer}]"), action: lval.clone() },
                        ConflictSource { origin: "TrueKeys Base".into(), section: format!("[{base}]"), action: bval.clone() },
                    ],
                });
            }
        }
    }
}

fn analyze_bindings_conflicts(
    bindings: &BindingsState,
    global_mod_keys: &BTreeMap<String, Vec<ConflictSource>>,
    items: &mut Vec<ConflictItem>,
) {
    // Check hard-blocked F5..F10 & global mod hotkey overlaps
    let mut seat_buckets: HashMap<(&str, String), Vec<String>> = HashMap::new();

    for meta in &bindings.slots_meta {
        let Some(raw) = bindings.slots.get(meta.key) else { continue };
        if raw.trim().is_empty() || raw.eq_ignore_ascii_case("none") {
            continue;
        }
        let seat = match meta.category {
            "vehicle" => "vehicle",
            "aircraft" => "aircraft",
            "minigame" => "minigame",
            _ => "on_foot",
        };
        for part in raw.split(',').map(|p| p.trim()).filter(|p| !p.is_empty()) {
            let Some(def) = vk_map::lookup_by_any_name(part) else { continue };
            if vk_map::is_hustler_program_key(def.vk) {
                items.push(ConflictItem {
                    severity: "error".into(),
                    key: def.hustler_name.into(),
                    context: "bindings.ini".into(),
                    message: format!("`bindings.ini` slot `{}` uses Hustler reserved key `{}` (F5–F10).", meta.key, def.hustler_name),
                    suggestion: "Rebind to a key outside F5–F10.".into(),
                    sources: vec![ConflictSource { origin: "bindings.ini".into(), section: seat.into(), action: meta.key.into() }],
                });
            }
            if let Some(mod_srcs) = global_mod_keys.get(def.truekeys_name) {
                let mut srcs = vec![ConflictSource {
                    origin: "bindings.ini".into(),
                    section: seat.into(),
                    action: meta.key.into(),
                }];
                srcs.extend(mod_srcs.clone());
                items.push(ConflictItem {
                    severity: "warning".into(),
                    key: def.hustler_name.into(),
                    context: format!("bindings.ini ({seat})"),
                    message: format!("`bindings.ini` slot `{}` (`{}`) overlaps with a mod hotkey.", meta.key, def.hustler_name),
                    suggestion: "Rebind either the slot or the mod hotkey if both trigger together.".into(),
                    sources: srcs,
                });
            }
            seat_buckets
                .entry((seat, def.hustler_name.to_ascii_lowercase()))
                .or_default()
                .push(meta.key.to_string());
        }
    }

    for ((seat, key_low), slots) in seat_buckets {
        if slots.len() > 1 {
            // Known intentional default pairs in `DEFAULT_BINDINGS_INI` (e.g. X=Space + Handbrake=Space, LT=Mouse2 + VehicleAim=Mouse2, LS=Ctrl + Dive=Ctrl)
            let is_known_intentional = (slots.contains(&"X".to_string()) && slots.contains(&"SwitchShoulder".to_string()))
                || (slots.contains(&"LS".to_string()) && slots.contains(&"Dive".to_string()))
                || (slots.contains(&"LT".to_string()) && slots.contains(&"VehicleAim".to_string()));
            items.push(ConflictItem {
                severity: if is_known_intentional { "info" } else { "warning" }.into(),
                key: key_low.to_ascii_uppercase(),
                context: format!("bindings.ini ({seat})"),
                message: format!("Slots {} share key `{}` in `{seat}` context.", slots.join(", "), key_low),
                suggestion: if is_known_intentional {
                    "Intentional context-gated default in Hustler mnk.rs.".into()
                } else {
                    "Consider separating these slots if they fire simultaneously.".into()
                },
                sources: slots
                    .into_iter()
                    .map(|s| ConflictSource {
                        origin: "bindings.ini".into(),
                        section: seat.into(),
                        action: s,
                    })
                    .collect(),
            });
        }
    }
}

/// Quick helper used by `controls:check_conflicts` to evaluate a hypothetical rebind in-memory.
pub fn preview_proposed_truekeys(
    doc: &TrueKeysDoc,
    action_id: Option<&str>,
    proposed_key: &str,
    arbitration: &KbmArbitrationState,
    bindings: &BindingsState,
    mod_hotkeys: &ModHotkeysState,
) -> ConflictReport {
    let mut cloned = doc.clone();
    if let Some(id) = action_id {
        if cloned.apply_simple_rebind(id, proposed_key).is_ok() {
            return analyze_conflicts(arbitration, Some(&cloned), bindings, mod_hotkeys);
        }
    }
    preview_proposed_key(proposed_key, arbitration, Some(doc), bindings, mod_hotkeys)
}

/// Evaluates a hypothetical `bindings.ini` slot rebind in-memory.
pub fn preview_proposed_bindings_slot(
    slot: &str,
    proposed_key: &str,
    arbitration: &KbmArbitrationState,
    truekeys_doc: Option<&TrueKeysDoc>,
    bindings: &BindingsState,
    mod_hotkeys: &ModHotkeysState,
) -> ConflictReport {
    let mut cloned = bindings.clone();
    cloned.exists = true;
    cloned.enabled = true;
    cloned
        .slots
        .insert(slot.to_string(), proposed_key.to_string());
    analyze_conflicts(arbitration, truekeys_doc, &cloned, mod_hotkeys)
}

/// Evaluates any arbitrary candidate key (for Key Capture modal live preview across reserved
/// keys, synthetic F13–F23, global mod hotkeys, and active TrueKeys / bindings.ini uses).
pub fn preview_proposed_key(
    proposed_key: &str,
    arbitration: &KbmArbitrationState,
    truekeys_doc: Option<&TrueKeysDoc>,
    bindings: &BindingsState,
    mod_hotkeys: &ModHotkeysState,
) -> ConflictReport {
    let mut items = Vec::new();
    let trimmed = proposed_key.trim();
    let Some(def) = vk_map::lookup_by_any_name(trimmed) else {
        return ConflictReport {
            error_count: 0,
            warning_count: 0,
            info_count: 0,
            items,
        };
    };

    if def.is_synthetic_truekeys {
        items.push(ConflictItem {
            severity: "error".into(),
            key: def.truekeys_name.into(),
            context: "reserved".into(),
            message: format!(
                "`{}` is a TrueKeys synthetic internal key (F13–F23) and cannot be bound directly.",
                def.truekeys_name
            ),
            suggestion: "Choose a physical keyboard or mouse key.".into(),
            sources: vec![ConflictSource {
                origin: "TrueKeys".into(),
                section: "[native] plumbing".into(),
                action: "Synthetic internal key".into(),
            }],
        });
    }

    let reserved_desc = match def.vk {
        0x76 => Some("Hustler First-Person Toggle (F7)"),
        0x78 => Some("Hustler Performance Overlay (F9)"),
        0x79 => Some("Hustler In-Game Settings Overlay (F10)"),
        0x77 if arbitration.truekeys_dll_active => Some("TrueKeys Timeline Recording (F8)"),
        0x7A if arbitration.truekeys_dll_active => Some("TrueKeys Context Dump (F11)"),
        0x74 if arbitration.bindings_enabled => Some("Hustler Force On-Foot Mode (F5)"),
        0x75 if arbitration.bindings_enabled => Some("Hustler Cursor Unlock (F6)"),
        0x77 if arbitration.bindings_enabled => Some("Hustler Vehicle Auto-Center (F8)"),
        _ => None,
    };
    if let Some(desc) = reserved_desc {
        items.push(ConflictItem {
            severity: "error".into(),
            key: def.truekeys_name.into(),
            context: "reserved".into(),
            message: format!("`{}` collides with reserved `{desc}`.", def.display_label),
            suggestion: "Choose a key outside reserved engine/diagnostic hotkeys.".into(),
            sources: vec![ConflictSource {
                origin: "Engine / Host".into(),
                section: "reserved".into(),
                action: desc.into(),
            }],
        });
    }

    // Check against active global mod hotkeys
    let mut mod_hits = Vec::new();
    if mod_hotkeys.vicehook.exists && mod_hotkeys.vicehook.reload_key == def.vk {
        mod_hits.push(ConflictSource {
            origin: "ViceHook".into(),
            section: "ViceHook.ini [keys]".into(),
            action: "reload_key".into(),
        });
    }
    if mod_hotkeys.vicehook.console_key == Some(def.vk) {
        mod_hits.push(ConflictSource {
            origin: "ViceHook".into(),
            section: "ViceHook.ini [keys]".into(),
            action: "console_key".into(),
        });
    }
    if mod_hotkeys.driving_overhaul.exists {
        for &(k, label, _) in DRIVING_OVERHAUL_VK_KEYS {
            if mod_hotkeys.driving_overhaul.keys.get(k) == Some(&def.vk) {
                mod_hits.push(ConflictSource {
                    origin: "DrivingOverhaul".into(),
                    section: "DrivingOverhaul.ini".into(),
                    action: label.into(),
                });
            }
        }
    }
    if mod_hotkeys.kerosene.exists {
        for (k, val) in &mod_hotkeys.kerosene.hotkeys {
            let eff = if val.eq_ignore_ascii_case("auto") && k == "menu_key" {
                "F4"
            } else {
                val.as_str()
            };
            if vk_map::lookup_by_any_name(eff).is_some_and(|d| d.vk == def.vk) {
                mod_hits.push(ConflictSource {
                    origin: "Kerosene".into(),
                    section: "Kerosene/settings.ini".into(),
                    action: k.clone(),
                });
            }
        }
    }
    if mod_hotkeys.nofilter.exists
        && vk_map::lookup_by_any_name(&mod_hotkeys.nofilter.compare_key)
            .is_some_and(|d| d.vk == def.vk)
    {
        mod_hits.push(ConflictSource {
            origin: "NoFilter".into(),
            section: "bin/scripts/nofilter.luau".into(),
            action: "compare_key".into(),
        });
    }
    if !mod_hits.is_empty() {
        let labels: Vec<String> = mod_hits
            .iter()
            .map(|s| format!("{} ({})", s.origin, s.action))
            .collect();
        items.push(ConflictItem {
            severity: "error".into(),
            key: def.truekeys_name.into(),
            context: "mod_hotkeys".into(),
            message: format!(
                "`{}` is already assigned to global mod hotkey: {}.",
                def.display_label,
                labels.join(", ")
            ),
            suggestion: "Pick another key or rebind the conflicting mod hotkey.".into(),
            sources: mod_hits,
        });
    }

    // Check existing TrueKeys / bindings.ini occurrences as informational / warning previews
    if let Some(doc) = truekeys_doc {
        if arbitration.truekeys_dll_active || arbitration.active_engine == "truekeys" {
            let mut tk_hits = Vec::new();
            for sec in doc.section_views() {
                if matches!(sec.name.as_str(), "options" | "mouse" | "groups") {
                    continue;
                }
                for entry in sec.entries {
                    if !entry.in_generated_block
                        && vk_map::lookup_by_any_name(&entry.key).is_some_and(|d| d.vk == def.vk)
                    {
                        tk_hits.push(ConflictSource {
                            origin: "TrueKeys".into(),
                            section: format!("[{}]", sec.name),
                            action: entry.value,
                        });
                    }
                }
            }
            if !tk_hits.is_empty() {
                items.push(ConflictItem {
                    severity: "warning".into(),
                    key: def.truekeys_name.into(),
                    context: "truekeys".into(),
                    message: format!(
                        "`{}` is currently bound in {} TrueKeys section(s).",
                        def.display_label,
                        tk_hits.len()
                    ),
                    suggestion: "Confirm whether the contexts overlap before saving.".into(),
                    sources: tk_hits,
                });
            }
        }
    } else if bindings.exists && bindings.enabled {
        let mut b_hits = Vec::new();
        for (slot, val) in &bindings.slots {
            if val
                .split(',')
                .any(|p| vk_map::lookup_by_any_name(p.trim()).is_some_and(|d| d.vk == def.vk))
            {
                b_hits.push(ConflictSource {
                    origin: "bindings.ini".into(),
                    section: "global".into(),
                    action: slot.clone(),
                });
            }
        }
        if !b_hits.is_empty() {
            items.push(ConflictItem {
                severity: "warning".into(),
                key: def.hustler_name.into(),
                context: "bindings.ini".into(),
                message: format!(
                    "`{}` is currently used by bindings.ini slot(s).",
                    def.display_label
                ),
                suggestion: "Verify those slots do not fire simultaneously.".into(),
                sources: b_hits,
            });
        }
    }

    let error_count = items.iter().filter(|i| i.severity == "error").count();
    let warning_count = items.iter().filter(|i| i.severity == "warning").count();
    let info_count = items.iter().filter(|i| i.severity == "info").count();
    ConflictReport {
        error_count,
        warning_count,
        info_count,
        items,
    }
}
