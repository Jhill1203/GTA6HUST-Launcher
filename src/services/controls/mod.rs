pub mod bindings;
pub mod conflicts;
pub mod mod_hotkeys;
pub mod truekeys;
pub mod vk_map;

use crate::core::backup;
use crate::core::config_io::{WritePolicy, atomic_write_bytes, patch_ini_file};
use crate::core::ini_patch::{Eol, IniOp, IniPatchMode, parse_ini};
use crate::core::paths::ConsoleTier;
use crate::core::prefs;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The 4 DualSense keys living in `data*/7952987A/settings.ini` (`[picture]`).
const DUALSENSE_SETTINGS_KEYS: &[(&str, &[&str])] = &[
    ("ds_speed_limiter", &["default", "off", "on"]),
    (
        "ds_haptics_gain",
        &[
            "default", "-12 dB", "-9 dB", "-6 dB", "-3 dB", "0 dB", "+3 dB", "+6 dB", "+9 dB",
            "+12 dB",
        ],
    ),
    ("ds_speaker", &["default", "off", "pad", "both"]),
    ("ds_police_radio", &["default", "off", "on"]),
];

/// Launch environment variables for DualSense / Prompts / Mouse / Menu behavior
/// persisted in `.launcher/launcher-prefs.json` (`env_overrides`) and injected by direct launch.
const INPUT_ENV_KEYS: &[&str] = &[
    "LARP_DUALSENSE",
    "LARP_DS_TRIGGERS",
    "LARP_DS_LIGHTBAR",
    "LARP_DS_HAPTICS",
    "LARP_DS_TOUCHPAD",
    "LARP_DS_SPEAKER_GAIN_DB",
    "LARP_DUALSENSE_BT",
    "LARP_DS_BT_MIN_RATE",
    "LARP_DS_BT_BUFFER",
    "LARP_PROMPTS",
    "LARP_MOUSE_RAW_THREAD",
    "LARP_MOUSE_RAW_BATCH",
    "LARP_MENU_HOVER",
    "LARP_MENU_TABS",
    "LARP_MENU_SEE_THROUGH",
    "LARP_NATIVE_PC_CONFIG",
];

/// Main IPC dispatcher for the `controls:*` namespace (`Worker 3: backend-controls`).
pub fn handle(op: &str, params: Value, ctx: &AppContext) -> ApiResult<Value> {
    match op {
        "get_state" => handle_get_state(params, ctx),
        "get_action_names" => handle_get_action_names(ctx),
        "switch_kbm_engine" => handle_switch_kbm_engine(params, ctx),
        "save_truekeys" => handle_save_truekeys(params, ctx),
        "save_bindings" => handle_save_bindings(params, ctx),
        "save_mod_hotkeys" => handle_save_mod_hotkeys(params, ctx),
        "save_dualsense" => handle_save_dualsense(params, ctx),
        "check_conflicts" => handle_check_conflicts(params, ctx),
        "start_capture" => handle_start_capture(params, ctx),
        "stop_capture" => handle_stop_capture(ctx),
        "reset_controls" => handle_reset_controls(params, ctx),
        other => Err(ApiError::not_found(format!(
            "Unknown controls command: controls:{other}"
        ))),
    }
}

fn resolve_console_tier(params: &Value, ctx: &AppContext) -> ConsoleTier {
    params
        .get("console")
        .and_then(|v| v.as_str())
        .and_then(ConsoleTier::from_str_opt)
        .unwrap_or_else(|| ctx.paths.read_console_tier())
}

fn tk_vodka_enabled(tk_doc: Option<&truekeys::TrueKeysDoc>) -> bool {
    tk_doc
        .and_then(|d| d.get_section_kv("options", "vodka"))
        .map(|v| !v.eq_ignore_ascii_case("off") && v != "0")
        .unwrap_or(true)
}

fn handle_get_action_names(ctx: &AppContext) -> ApiResult<Value> {
    let action_names = truekeys::read_truekeys_names(&ctx.paths.bin_truekeys_names());
    Ok(json!({
        "action_names_count": action_names.len(),
        "action_names": action_names,
    }))
}

fn handle_get_state(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let tier = resolve_console_tier(&params, ctx);
    let include_action_names = params
        .get("include_action_names")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let include_vk_table = params
        .get("include_vk_table")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let (tk_doc, tk_json) =
        truekeys::read_truekeys_state_with_options(&ctx.paths, include_action_names);
    let tk_vodka_on = tk_vodka_enabled(tk_doc.as_ref());

    let bstate = bindings::read_bindings_state(&ctx.paths);
    let arbitration = bindings::compute_arbitration(&ctx.paths, tk_vodka_on);
    let mod_hotkeys = mod_hotkeys::read_mod_hotkeys(
        &ctx.paths,
        arbitration.truekeys_dll_active,
        arbitration.bindings_enabled,
    );
    let dualsense = read_dualsense_state(ctx, tier);
    let conflict_report =
        conflicts::analyze_conflicts(&arbitration, tk_doc.as_ref(), &bstate, &mod_hotkeys);

    let game_snap = ctx.locks.snapshot();
    let game_running = ctx.locks.is_game_running();

    let mut payload = json!({
        "console": tier.as_str(),
        "arbitration": arbitration,
        "truekeys": tk_json,
        "bindings": bstate,
        "dualsense": dualsense,
        "mod_hotkeys": mod_hotkeys,
        "conflicts": conflict_report,
        "live_reload_status": {
            "game_running": game_running,
            "truekeys_eligible": !game_running || game_snap.truekeys_loaded_at_boot,
            "bindings_eligible": !game_running || game_snap.bindings_active_at_boot,
            "nofilter_eligible": !game_running || mod_hotkeys.vise.enable_luau_watch,
            "restart_only_locked": game_running,
        },
        "baselines": {
            "has_truekeys_baseline": ctx.paths.baselines_dir().join("truekeys_ini").join("manifest.json").is_file(),
            "has_truekeys_before_w4": ctx.paths.legacy_truekeys_before_w4().is_file(),
        }
    });
    if include_vk_table {
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("vk_table".to_string(), vk_map::key_table_json());
        }
    }
    Ok(payload)
}

fn read_dualsense_state(ctx: &AppContext, tier: ConsoleTier) -> Value {
    let ini_path = ctx.paths.settings_ini(tier);
    let parsed = std::fs::read(&ini_path)
        .map(|b| parse_ini(&b))
        .unwrap_or_default();

    let mut settings_vals = BTreeMap::new();
    for &(k, _) in DUALSENSE_SETTINGS_KEYS {
        let val = parsed.get_flat(k).unwrap_or("default").to_string();
        settings_vals.insert(k.to_string(), val);
    }

    let user_prefs = prefs::load_prefs(&ctx.paths);
    let mut env_vals = BTreeMap::new();
    for &k in INPUT_ENV_KEYS {
        if let Some(v) = user_prefs.env_overrides.get(k) {
            env_vals.insert(k.to_string(), v.clone());
        }
    }

    json!({
        "console": tier.as_str(),
        "settings_ini_path": ctx.paths.rel_to_root(&ini_path),
        "settings_ini_exists": ini_path.is_file(),
        "settings": settings_vals,
        "settings_schema": DUALSENSE_SETTINGS_KEYS.iter().map(|(k, choices)| json!({
            "key": k,
            "choices": choices,
        })).collect::<Vec<_>>(),
        "env_overrides": env_vals,
        "in_game_profile_note": "In-game controller button layout, stick deadzones, vibration strength, and aim assist are stored inside the binary Xbox save container (SettingsProfileSettings~...) and must be adjusted inside the game's Settings menu.",
    })
}

fn handle_switch_kbm_engine(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let target = params
        .get("target")
        .or_else(|| params.get("engine"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::validation("Missing `target` (`truekeys` or `hustler`)"))?;
    let res = bindings::switch_kbm_engine(ctx, target)?;
    let (tk_doc, _) = truekeys::read_truekeys_state(&ctx.paths);
    let arbitration = bindings::compute_arbitration(&ctx.paths, tk_vodka_enabled(tk_doc.as_ref()));
    Ok(json!({
        "result": res,
        "arbitration": arbitration,
    }))
}

fn handle_save_truekeys(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let allow_live = params
        .get("allow_live_reload")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let wait_status_ms = params
        .get("wait_status_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    let options_patch = extract_string_map(params.get("options"));
    let mouse_patch = extract_string_map(params.get("mouse"));
    let simple_rebinds: Vec<truekeys::SimpleRebindOp> = params
        .get("simple_rebinds")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()
        .map_err(|e| ApiError::validation(format!("Invalid `simple_rebinds`: {e}")))?
        .unwrap_or_default();
    let expert_ops: Vec<truekeys::ExpertOp> = params
        .get("expert_ops")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()
        .map_err(|e| ApiError::validation(format!("Invalid `expert_ops`: {e}")))?
        .unwrap_or_default();

    let (outcome, status) = truekeys::save_truekeys_changes(
        ctx,
        &options_patch,
        &mouse_patch,
        &simple_rebinds,
        &expert_ops,
        allow_live,
        wait_status_ms,
    )?;

    let (tk_doc, tk_json) = truekeys::read_truekeys_state(&ctx.paths);
    let bstate = bindings::read_bindings_state(&ctx.paths);
    let arb = bindings::compute_arbitration(&ctx.paths, tk_vodka_enabled(tk_doc.as_ref()));
    let mh = mod_hotkeys::read_mod_hotkeys(&ctx.paths, arb.truekeys_dll_active, arb.bindings_enabled);
    let report = conflicts::analyze_conflicts(&arb, tk_doc.as_ref(), &bstate, &mh);

    Ok(json!({
        "outcome": outcome,
        "truekeys_status": status,
        "truekeys": tk_json,
        "conflicts": report,
    }))
}

fn handle_save_bindings(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let allow_live = params
        .get("allow_live_reload")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let seed_defaults = params
        .get("seed_defaults_if_empty")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let options_patch = extract_string_map(params.get("options"));
    let slots_patch = extract_string_map(params.get("slots"));

    let outcome = bindings::save_bindings_changes(
        ctx,
        &options_patch,
        &slots_patch,
        allow_live,
        seed_defaults,
    )?;

    let bstate = bindings::read_bindings_state(&ctx.paths);
    let (tk_doc, _) = truekeys::read_truekeys_state(&ctx.paths);
    let arb = bindings::compute_arbitration(&ctx.paths, tk_vodka_enabled(tk_doc.as_ref()));
    let mh = mod_hotkeys::read_mod_hotkeys(&ctx.paths, arb.truekeys_dll_active, arb.bindings_enabled);
    let report = conflicts::analyze_conflicts(&arb, tk_doc.as_ref(), &bstate, &mh);

    Ok(json!({
        "outcome": outcome,
        "bindings": bstate,
        "conflicts": report,
    }))
}

fn handle_save_mod_hotkeys(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let allow_live = params
        .get("allow_live_reload")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let res = mod_hotkeys::save_mod_hotkeys(ctx, &params, allow_live)?;
    let (tk_doc, _) = truekeys::read_truekeys_state(&ctx.paths);
    let bstate = bindings::read_bindings_state(&ctx.paths);
    let arb = bindings::compute_arbitration(&ctx.paths, tk_vodka_enabled(tk_doc.as_ref()));
    let mh = mod_hotkeys::read_mod_hotkeys(&ctx.paths, arb.truekeys_dll_active, arb.bindings_enabled);
    let report = conflicts::analyze_conflicts(&arb, tk_doc.as_ref(), &bstate, &mh);

    Ok(json!({
        "result": res,
        "mod_hotkeys": mh,
        "conflicts": report,
    }))
}

fn handle_save_dualsense(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot modify DualSense settings.ini / launch env options while the game is running",
        ));
    }
    let tier = resolve_console_tier(&params, ctx);

    let mut settings_outcome = None;
    if let Some(settings_obj) = params.get("settings").and_then(|v| v.as_object()) {
        let mut ops = Vec::new();
        for (k, v) in settings_obj {
            let val_str = v
                .as_str()
                .ok_or_else(|| ApiError::validation(format!("DualSense `{k}` must be a string")))?
                .trim();
            let (_, allowed) = DUALSENSE_SETTINGS_KEYS
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(k))
                .ok_or_else(|| ApiError::validation(format!("Unknown DualSense settings key `{k}`")))?;
            let canon = allowed
                .iter()
                .copied()
                .find(|c| c.eq_ignore_ascii_case(val_str))
                .ok_or_else(|| {
                    ApiError::validation(format!(
                        "Invalid value `{val_str}` for `{k}` (expected one of: {})",
                        allowed.join(", ")
                    ))
                })?;
            ops.push(IniOp::set(Some("picture"), k.as_str(), canon));
        }

        if !ops.is_empty() {
            let ini_path = ctx.paths.settings_ini(tier);
            if tier == ConsoleTier::SeriesS && !ini_path.is_file() {
                // Match PLAY.cmd:157-161 bootstrap for fresh Series S settings.ini
                let seed = "; The settings with the Series S. F10 in the game changes them.\n[picture]\nresolution = 1920x1080\n";
                let seed_policy = WritePolicy::strict("controls", "bootstrap_series_s_settings");
                atomic_write_bytes(ctx, &ini_path, seed.as_bytes(), &seed_policy)?;
            }
            let policy = WritePolicy::strict("controls", "update_dualsense_settings");
            let out = patch_ini_file(
                ctx,
                &ini_path,
                IniPatchMode::FlatWithSectionHints,
                &ops,
                Eol::Lf,
                &policy,
            )?;
            settings_outcome = Some(out);
        }
    }

    let mut prefs_changed = false;
    if let Some(env_obj) = params.get("env_overrides").and_then(|v| v.as_object()) {
        let mut user_prefs = prefs::load_prefs(&ctx.paths);
        for (k, v) in env_obj {
            if !INPUT_ENV_KEYS.contains(&k.as_str()) {
                return Err(ApiError::validation(format!(
                    "Env var `{k}` is not a recognized DualSense/input launch variable"
                )));
            }
            if v.is_null() {
                if user_prefs.env_overrides.remove(k).is_some() {
                    prefs_changed = true;
                }
            } else if let Some(s) = v.as_str() {
                let t = s.trim();
                if t.is_empty() || t.eq_ignore_ascii_case("default") {
                    if user_prefs.env_overrides.remove(k).is_some() {
                        prefs_changed = true;
                    }
                } else {
                    validate_input_env_value(k, t)?;
                    if user_prefs.env_overrides.get(k).map(|x| x.as_str()) != Some(t) {
                        user_prefs.env_overrides.insert(k.clone(), t.to_string());
                        prefs_changed = true;
                    }
                }
            } else {
                return Err(ApiError::validation(format!(
                    "Env override `{k}` must be string or null"
                )));
            }
        }
        if prefs_changed {
            prefs::save_prefs(ctx, &user_prefs)?;
        }
    }

    Ok(json!({
        "settings_outcome": settings_outcome,
        "env_overrides_changed": prefs_changed,
        "dualsense": read_dualsense_state(ctx, tier),
    }))
}

fn validate_input_env_value(key: &str, val: &str) -> ApiResult<()> {
    match key {
        "LARP_DUALSENSE" => {
            if !["0", "1", "off", "auto", "native"]
                .iter()
                .any(|c| c.eq_ignore_ascii_case(val))
            {
                return Err(ApiError::validation(
                    "LARP_DUALSENSE must be 0, 1, off, auto, or native",
                ));
            }
        }
        "LARP_DS_TRIGGERS" => {
            if !["0", "1", "2", "3", "off", "on", "auto"]
                .iter()
                .any(|c| c.eq_ignore_ascii_case(val))
            {
                return Err(ApiError::validation(
                    "LARP_DS_TRIGGERS must be auto, 0/off, 1/on, 2 (test), or 3 (demo)",
                ));
            }
        }
        "LARP_DS_LIGHTBAR" => {
            let named = ["off", "blue", "red", "amber", "orange", "magenta", "pink", "white"];
            let hex = val.strip_prefix('#').unwrap_or(val);
            let is_hex = hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit());
            if !is_hex && !named.iter().any(|c| c.eq_ignore_ascii_case(val)) {
                return Err(ApiError::validation(
                    "LARP_DS_LIGHTBAR must be off/blue/red/amber/magenta/white or #RRGGBB",
                ));
            }
        }
        "LARP_DS_TOUCHPAD" => {
            if !["0", "off", "on", "1", "auto", "split", "map"]
                .iter()
                .any(|c| c.eq_ignore_ascii_case(val))
            {
                return Err(ApiError::validation(
                    "LARP_DS_TOUCHPAD must be off, on/auto, or split",
                ));
            }
        }
        "LARP_PROMPTS" => {
            if !["auto", "keys", "xbox", "playstation", "ps", "0"]
                .iter()
                .any(|c| c.eq_ignore_ascii_case(val))
            {
                return Err(ApiError::validation(
                    "LARP_PROMPTS must be auto, keys, xbox, or playstation",
                ));
            }
        }
        "LARP_DS_BT_BUFFER" => {
            let n: u16 = val.parse().map_err(|_| {
                ApiError::validation("LARP_DS_BT_BUFFER must be an integer (8..=127 ms)")
            })?;
            if !(8..=127).contains(&n) {
                return Err(ApiError::validation("LARP_DS_BT_BUFFER must be 8..=127 ms"));
            }
        }
        "LARP_DS_BT_MIN_RATE" => {
            val.parse::<u32>().map_err(|_| {
                ApiError::validation("LARP_DS_BT_MIN_RATE must be a non-negative integer (Hz)")
            })?;
        }
        "LARP_DS_SPEAKER_GAIN_DB" => {
            let f: f32 = val.parse().map_err(|_| {
                ApiError::validation("LARP_DS_SPEAKER_GAIN_DB must be a float (-24..+24)")
            })?;
            if !f.is_finite() || !(-24.0..=24.0).contains(&f) {
                return Err(ApiError::validation(
                    "LARP_DS_SPEAKER_GAIN_DB must be within -24..=+24 dB",
                ));
            }
        }
        _ => {}
    }
    Ok(())
}

fn handle_check_conflicts(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let (tk_doc, _) = truekeys::read_truekeys_state(&ctx.paths);
    let bstate = bindings::read_bindings_state(&ctx.paths);
    let arb = bindings::compute_arbitration(&ctx.paths, tk_vodka_enabled(tk_doc.as_ref()));
    let mh = mod_hotkeys::read_mod_hotkeys(&ctx.paths, arb.truekeys_dll_active, arb.bindings_enabled);

    if let Some(proposed) = params.get("proposed").and_then(|v| v.as_object()) {
        if let Some(key_str) = proposed.get("key").and_then(|v| v.as_str()) {
            if let Some(slot) = proposed.get("bindings_slot").and_then(|v| v.as_str()) {
                let report = conflicts::preview_proposed_bindings_slot(
                    slot,
                    key_str,
                    &arb,
                    tk_doc.as_ref(),
                    &bstate,
                    &mh,
                );
                return Ok(serde_json::to_value(report).map_err(|e| ApiError::internal(e.to_string()))?);
            }
            if let (Some(doc), Some(action_id)) = (
                tk_doc.as_ref(),
                proposed.get("action_id").and_then(|v| v.as_str()),
            ) {
                let report = conflicts::preview_proposed_truekeys(
                    doc,
                    Some(action_id),
                    key_str,
                    &arb,
                    &bstate,
                    &mh,
                );
                return Ok(serde_json::to_value(report).map_err(|e| ApiError::internal(e.to_string()))?);
            }
            let report = conflicts::preview_proposed_key(
                key_str,
                &arb,
                tk_doc.as_ref(),
                &bstate,
                &mh,
            );
            return Ok(serde_json::to_value(report).map_err(|e| ApiError::internal(e.to_string()))?);
        }
    }

    let report = conflicts::analyze_conflicts(&arb, tk_doc.as_ref(), &bstate, &mh);
    Ok(serde_json::to_value(report).map_err(|e| ApiError::internal(e.to_string()))?)
}

fn handle_start_capture(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let mode = params
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("single_key");
    let valid_modes = ["single_key", "chord", "vk_only", "pad_single", "pad_combo"];
    if !valid_modes.contains(&mode) {
        return Err(ApiError::validation(format!(
            "Invalid capture mode `{mode}` (expected one of: {})",
            valid_modes.join(", ")
        )));
    }
    ctx.emitter.set_capture_mode(true, Some(mode.to_string()));
    Ok(json!({
        "capturing": true,
        "mode": mode,
        "rules": {
            "reject_wheel": mode == "vk_only" || mode == "chord",
            "reject_synthetic_f13_f23": true,
            "accumulate_modifiers": mode == "chord",
            "capture_on_modifier_keydown": mode == "single_key" || mode == "vk_only",
            "gamepad_only": mode == "pad_single" || mode == "pad_combo",
        }
    }))
}

fn handle_stop_capture(ctx: &AppContext) -> ApiResult<Value> {
    ctx.emitter.set_capture_mode(false, None);
    Ok(json!({ "capturing": false }))
}

fn handle_reset_controls(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot reset controls while the game is running",
        ));
    }
    let target = params
        .get("target")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            ApiError::validation(
                "Missing `target` (`truekeys_baseline`, `truekeys_before_w4`, or `bindings_default`)",
            )
        })?;

    match target {
        "bindings_default" => {
            let enabled = params.get("enabled").and_then(|v| v.as_bool());
            let out = bindings::reset_bindings_to_default(ctx, enabled)?;
            Ok(json!({ "target": target, "outcome": out }))
        }
        "truekeys_baseline" => {
            let base_file = ctx
                .paths
                .baselines_dir()
                .join("truekeys_ini")
                .join("truekeys.ini");
            if !base_file.is_file() {
                return Err(ApiError::not_found(
                    "No initial TrueKeys baseline exists yet (baseline is captured automatically before your first edit).",
                ));
            }
            let bytes = std::fs::read(&base_file)?;
            let policy = WritePolicy::strict("controls", "reset_truekeys_baseline");
            let out = atomic_write_bytes(ctx, &ctx.paths.bin_truekeys_ini(), &bytes, &policy)?;
            Ok(json!({ "target": target, "outcome": out }))
        }
        "truekeys_before_w4" => {
            let bak = ctx.paths.legacy_truekeys_before_w4();
            if !bak.is_file() {
                return Err(ApiError::not_found(
                    "Legacy backup `backups/truekeys.ini.before-w4.bak` does not exist",
                ));
            }
            let bytes = std::fs::read(&bak)?;
            let _ = backup::ensure_baseline(&ctx.paths, &ctx.paths.bin_truekeys_ini(), "truekeys_ini");
            let policy = WritePolicy::strict("controls", "restore_truekeys_before_w4");
            let out = atomic_write_bytes(ctx, &ctx.paths.bin_truekeys_ini(), &bytes, &policy)?;
            Ok(json!({ "target": target, "outcome": out }))
        }
        other => Err(ApiError::validation(format!(
            "Unknown reset target `{other}`"
        ))),
    }
}

fn extract_string_map(val: Option<&Value>) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Some(obj) = val.and_then(|v| v.as_object()) else {
        return map;
    };
    for (k, v) in obj {
        if let Some(s) = v.as_str() {
            map.insert(k.clone(), s.to_string());
        } else if let Some(b) = v.as_bool() {
            map.insert(k.clone(), b.to_string());
        } else if let Some(n) = v.as_i64() {
            map.insert(k.clone(), n.to_string());
        } else if let Some(n) = v.as_f64() {
            map.insert(k.clone(), n.to_string());
        }
    }
    map
}

// ============================================================================
// Comprehensive Unit Tests (100% isolated inside %TEMP% via TempDir)
// ============================================================================
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::protocol::ErrorCode;
    use tempfile::TempDir;

    const SAMPLE_TRUEKEYS: &str = "\
# header comment\r\n\
[options]\r\n\
aim_key = Mouse2\r\n\
tap_ms = 120\r\n\
vodka = on\r\n\
host_pad = auto\r\n\
\r\n\
[native]\r\n\
Space = JUMP\r\n\
Space = VEH_HANDBRAKE VEH_HANDBRAKE_ALT VEH_PUSHBIKE_JUMP\r\n\
Tab = OPEN_WHEEL_MENU ID_34B   # keep wheel open\r\n\
R = RELOAD MELEE_FIRE\r\n\
Mouse2 = AIM INTERACT_LOCKON MELEE_STRAFE\r\n\
E = INTERACT_LOCKON_VEH VEH_FLY_VERTICAL_FLIGHT_MODE\r\n\
H = VEH_HEADLIGHT_NEXT VEH_SHUFFLE VEH_PUSHBIKE_BELL\r\n\
B = VEH_CAR_BOOST\r\n\
G = VEH_HORN\r\n\
W = VEH_BOAT_ACCELERATE VEH_FLY_THROTTLE_UP\r\n\
S = VEH_BRAKE VEH_CAR_BRAKE\r\n\
CapsLock = SPECIAL_ABILITY\r\n\
F14 = SPECIAL_ABILITY\r\n\
F13 = FRONTEND_LB GAME_MENU_TAB_LEFT\r\n\
F16 = SWITCH_SHOULDER\r\n\
F21 = PICKUP\r\n\
F22 = CONTEXT CONTEXT_Y LOOT TALK\r\n\
F23 = MELEE_ATTACK\r\n\
# >>> generated from the game's own binding table\r\n\
Space = CONTEXT_A MELEE_BLOCK\r\n\
Space = DROP REVIVE\r\n\
F22 = SWITCH_CAMERA IGNITE\r\n\
# <<< generated\r\n\
\r\n\
[mouse]\r\n\
camera = native\r\n\
sensitivity = 1.0\r\n\
invert_y = false\r\n\
\r\n\
[common]\r\n\
Tab = key:F13   # wheel tab hold\r\n\
CapsLock = key:F14   # focus dual-key\r\n\
E = key:F22\r\n\
Mouse5 = key:N   # custom user alias\r\n\
\r\n\
[foot]\r\n\
W = @LS_UP\r\n\
E = short(0-80):key:F21 short(115-195):key:F22 hold:key:F22\r\n\
X = tap:key:Tab   # holster\r\n\
R = key:F23\r\n\
\r\n\
[aim : -]\r\n\
X = key:F16\r\n\
\r\n\
[vehicle]\r\n\
W = LOCKPICK_LEFT_UD*-1 VEH_ACCELERATE*level VEH_CAR_ACCELERATE*level\r\n\
S = LOCKPICK_LEFT_UD\r\n\
E = key:F22 layer:talk\r\n\
H = key:H INTERACT_LOCKON_NEG INTERACT_NEG\r\n\
B = VEH_CAR_BOOST VEH_HORN\r\n\
G = VEH_HORN\r\n\
\r\n\
[bicycle : vehicle]\r\n\
W = VEH_PUSHBIKE_PEDAL VEH_PUSHBIKE_PEDAL_ALT\r\n\
\r\n\
[heli : vehicle]\r\n\
E = key:F22\r\n\
Num8 = @PITCH_DOWN\r\n\
\r\n\
[plane : vehicle]\r\n\
E = key:F22\r\n\
Num8 = @PITCH_DOWN\r\n";

    fn setup_fixture() -> (TempDir, AppContext) {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let bin = root.join("bin");
        std::fs::create_dir_all(bin.join("mods")).unwrap();
        std::fs::create_dir_all(bin.join("plugins").join("Kerosene")).unwrap();
        std::fs::create_dir_all(bin.join("scripts")).unwrap();
        std::fs::create_dir_all(root.join("data").join("7952987A")).unwrap();

        std::fs::write(root.join("bindings.ini"), b"Enabled = 0  # truekeys\r\n").unwrap();
        std::fs::write(bin.join("mods").join("truekeys.dll"), b"mock-dll").unwrap();
        std::fs::write(bin.join("truekeys.ini"), SAMPLE_TRUEKEYS.as_bytes()).unwrap();
        std::fs::write(
            bin.join("truekeys-status.txt"),
            b"# status\nversion 0.6.2\nloads 2\nproblems 0\n",
        )
        .unwrap();
        std::fs::write(
            bin.join("truekeys-names-1.txt"),
            b"INPUT_ name scan 1\n0x05f  INPUT_ACCURATE_AIM  0x406adfae  mapped  x8\n0x034  INPUT_AIM  0xf84fa74f  mapped  x43\n",
        )
        .unwrap();
        std::fs::write(bin.join("ViceHook.ini"), b"[keys]\r\nreload_key=145\r\n").unwrap();
        std::fs::write(
            bin.join("vise.ini"),
            b"[vise]\nenable_luau_watch = true\nhide_cursor = false\n",
        )
        .unwrap();
        std::fs::write(
            bin.join("plugins").join("DrivingOverhaul.ini"),
            b"upshift_key=36\r\ndownshift_key=35\r\nhood_cam_key=113\r\nhud_key=116\r\nmode_button=0\r\ntc_button=9\r\nsc_button=8\r\nupshift_pad=5\r\ndownshift_pad=6\r\n",
        )
        .unwrap();
        std::fs::write(
            bin.join("plugins").join("Kerosene").join("settings.ini"),
            b"# Kerosene\nmenu_key=auto\nclean_key=none\nmenu_pad=auto\npad_combo_window=150\n",
        )
        .unwrap();
        std::fs::write(
            bin.join("plugins").join("WardrobeStudio.ini"),
            b"[Shop]\r\nmouse_zoom=1\r\nturn_keys_block=1\r\nturn_keys_guard=1\r\ntruekeys_arrows=1\r\n",
        )
        .unwrap();
        std::fs::write(
            bin.join("scripts").join("nofilter.luau"),
            b"-- header\nlocal SETTINGS = {\n\tvignette = true,\n\tcompare_key = \"F12\",\n}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("data").join("7952987A").join("settings.ini"),
            b"[picture]\nds_speaker = pad\n",
        )
        .unwrap();

        let ctx = AppContext::new_for_test(root);
        (tmp, ctx)
    }

    #[test]
    fn truekeys_lossless_roundtrip_preserves_duplicates_generated_comments_and_crlf() {
        let doc = truekeys::TrueKeysDoc::parse(SAMPLE_TRUEKEYS.as_bytes());
        assert_eq!(doc.to_bytes(), SAMPLE_TRUEKEYS.as_bytes());

        // Additive duplicate `Space =` entries in [native] MUST ALL survive!
        let sections = doc.section_views();
        let native = sections.iter().find(|s| s.name == "native").unwrap();
        let space_entries: Vec<_> = native
            .entries
            .iter()
            .filter(|e| e.key == "Space")
            .collect();
        assert_eq!(space_entries.len(), 4);
        assert_eq!(
            space_entries.iter().filter(|e| e.in_generated_block).count(),
            2
        );
    }

    #[test]
    fn truekeys_paired_f13_f23_focus_wheel_and_interact_rebinds_are_atomic() {
        let (_tmp, ctx) = setup_fixture();

        handle(
            "save_truekeys",
            json!({
                "simple_rebinds": [
                    { "id": "focus_mode", "key": "Mouse4" },
                    { "id": "weapon_wheel", "key": "Q" },
                    { "id": "interact_loot_carry", "key": "F" },
                ],
                "mouse": { "sensitivity": "1.35", "invert_y": "true" },
                "options": { "tap_ms": "150" }
            }),
            &ctx,
        )
        .unwrap();

        let updated = std::fs::read_to_string(ctx.paths.bin_truekeys_ini()).unwrap();
        // 1. Focus Mode updated BOTH [native] & [common], leaving F14 plumbing untouched!
        assert!(updated.contains("Mouse4 = SPECIAL_ABILITY\r\n"));
        assert!(updated.contains("F14 = SPECIAL_ABILITY\r\n"));
        assert!(updated.contains("Mouse4 = key:F14   # focus dual-key\r\n"));
        // 2. Weapon Wheel updated [native] + [common] + [foot] holster `tap:key:Q`, leaving F13 untouched!
        assert!(updated.contains("Q = OPEN_WHEEL_MENU ID_34B   # keep wheel open\r\n"));
        assert!(updated.contains("F13 = FRONTEND_LB GAME_MENU_TAB_LEFT\r\n"));
        assert!(updated.contains("Q = key:F13   # wheel tab hold\r\n"));
        assert!(updated.contains("X = tap:key:Q   # holster\r\n"));
        // 3. Interact synced across [common], [foot], [vehicle], [heli], [plane], [native], leaving F21/F22 untouched!
        assert!(updated.contains("F = key:F22\r\n"));
        assert!(updated.contains("F = short(0-80):key:F21 short(115-195):key:F22 hold:key:F22\r\n"));
        assert!(updated.contains("F = key:F22 layer:talk\r\n"));
        assert!(updated.contains("F = INTERACT_LOCKON_VEH VEH_FLY_VERTICAL_FLIGHT_MODE\r\n"));
        assert!(updated.contains("F21 = PICKUP\r\n"));
        assert!(updated.contains("F22 = CONTEXT CONTEXT_Y LOOT TALK\r\n"));
        // 4. Generated block + custom Mouse5 alias + CRLF preserved!
        assert!(updated.contains("# >>> generated from the game's own binding table\r\nSpace = CONTEXT_A MELEE_BLOCK\r\n"));
        assert!(updated.contains("Mouse5 = key:N   # custom user alias\r\n"));
        // 5. Mouse & options updated cleanly
        assert!(updated.contains("sensitivity = 1.35\r\n"));
        assert!(updated.contains("invert_y = true\r\n"));
        assert!(updated.contains("tap_ms = 150\r\n"));
        // 6. Synthetic F14 rejected as user key
        let err = handle(
            "save_truekeys",
            json!({ "simple_rebinds": [{ "id": "jump", "key": "F14" }] }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
    }

    #[test]
    fn vicehook_decimal_vk_driving_kerosene_and_nofilter_editing() {
        let (_tmp, ctx) = setup_fixture();

        // Passing key name `"Insert"` to ViceHook MUST write decimal `45`, NEVER `"Insert"`!
        handle(
            "save_mod_hotkeys",
            json!({
                "vicehook": { "reload_key": "Insert" },
                "driving_overhaul": {
                    "keys": { "hood_cam_key": "F3" },
                    "pad_buttons": { "mode_button": 7 }
                },
                "kerosene": {
                    "hotkeys": { "clean_key": "PageUp", "ghost_key": "ScrollLock" },
                    "pad_combos": { "clean_pad": "lb+x" },
                    "pad_combo_window": 180
                },
                "nofilter": { "compare_key": "F6" }
            }),
            &ctx,
        )
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(ctx.paths.bin_vicehook_ini()).unwrap(),
            "[keys]\r\nreload_key=45\r\n"
        );
        let dr = std::fs::read_to_string(ctx.paths.bin_plugins_dir().join("DrivingOverhaul.ini")).unwrap();
        assert!(dr.contains("hood_cam_key=114\r\n"));
        assert!(dr.contains("mode_button=7\r\n"));

        // Kerosene must emit spaced canonical names (`Page Up`, `Scroll Lock`)
        let ks = std::fs::read_to_string(
            ctx.paths.bin_plugins_dir().join("Kerosene").join("settings.ini"),
        )
        .unwrap();
        assert!(ks.contains("clean_key=Page Up\n"));
        assert!(ks.contains("ghost_key=Scroll Lock\n"));
        assert!(ks.contains("clean_pad=LB+X\n"));
        assert!(ks.contains("pad_combo_window=180\n"));

        // nofilter.luau surgical table patch
        let nf = std::fs::read_to_string(ctx.paths.bin_scripts_dir().join("nofilter.luau")).unwrap();
        assert!(nf.contains("\tcompare_key = \"F6\",\n"));
        assert!(nf.contains("\tvignette = true,\n"));

        // Reject WheelUp for ViceHook (not a Win32 VK)
        let err = handle(
            "save_mod_hotkeys",
            json!({ "vicehook": { "reload_key": "WheelUp" } }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
    }

    #[test]
    fn live_reload_lock_policy_and_kbm_engine_switch() {
        let (_tmp, ctx) = setup_fixture();

        // Simulate running game with TrueKeys loaded at boot
        ctx.locks.set_test_locked(true, true, false);

        // Default (allow_live_reload omitted) -> 423 LOCKED
        let err = handle(
            "save_truekeys",
            json!({ "mouse": { "sensitivity": "1.2" } }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::Locked);

        // Opt-in live reload for TrueKeys -> ALLOWED
        let ok = handle(
            "save_truekeys",
            json!({ "allow_live_reload": true, "mouse": { "sensitivity": "1.2" } }),
            &ctx,
        )
        .unwrap();
        assert_eq!(ok["outcome"]["changed"], true);

        // Opt-in live reload for ViceHook / Kerosene -> STILL 423 LOCKED!
        let err_vh = handle(
            "save_mod_hotkeys",
            json!({ "allow_live_reload": true, "vicehook": { "reload_key": 145 } }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err_vh.code, ErrorCode::Locked);

        // Opt-in live reload for nofilter.luau (enable_luau_watch = true) -> ALLOWED!
        handle(
            "save_mod_hotkeys",
            json!({ "allow_live_reload": true, "nofilter": { "compare_key": "F3" } }),
            &ctx,
        )
        .unwrap();

        // Unlock game and switch KBM engine from TrueKeys -> Hustler
        ctx.locks.set_test_locked(false, false, false);
        let sw = handle("switch_kbm_engine", json!({ "target": "hustler" }), &ctx).unwrap();
        assert_eq!(sw["arbitration"]["active_engine"], "hustler");
        assert!(ctx.paths.bin_mods_dir().join(".disabled").join("truekeys.dll").is_file());
        assert!(!ctx.paths.bin_mods_dir().join("truekeys.dll").is_file());

        // Hustler bindings.ini must reject F5..F10
        let f5_err = handle(
            "save_bindings",
            json!({ "slots": { "Horn": "F5" } }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(f5_err.code, ErrorCode::Validation);
    }

    #[test]
    fn dualsense_persistence_and_get_state_smoke() {
        let (_tmp, ctx) = setup_fixture();

        handle(
            "save_dualsense",
            json!({
                "console": "x",
                "settings": { "ds_speaker": "both", "ds_haptics_gain": "+6 dB" },
                "env_overrides": { "LARP_DS_LIGHTBAR": "#F24998", "LARP_DS_TOUCHPAD": "split" }
            }),
            &ctx,
        )
        .unwrap();

        let ini = std::fs::read_to_string(ctx.paths.settings_ini(ConsoleTier::SeriesX)).unwrap();
        assert!(ini.contains("ds_speaker = both\n"));
        assert!(ini.contains("ds_haptics_gain = +6 dB\n"));

        let state = handle("get_state", json!({}), &ctx).unwrap();
        assert_eq!(state["arbitration"]["active_engine"], "truekeys");
        assert_eq!(state["dualsense"]["settings"]["ds_speaker"], "both");
        assert_eq!(state["dualsense"]["env_overrides"]["LARP_DS_LIGHTBAR"], "#F24998");
        assert_eq!(state["truekeys"]["action_names_count"], 2);
    }

    #[test]
    fn truekeys_custom_fallback_and_expert_mode_guards() {
        let (_tmp, ctx) = setup_fixture();

        // Manually diverge [common] Tab = key:F13 vs [native] Z = OPEN_WHEEL_MENU
        let tk_path = ctx.paths.bin_truekeys_ini();
        let mutated = SAMPLE_TRUEKEYS.replace("Tab = OPEN_WHEEL_MENU", "Z = OPEN_WHEEL_MENU");
        std::fs::write(&tk_path, mutated.as_bytes()).unwrap();

        let state = handle("get_state", json!({}), &ctx).unwrap();
        let wheel = state["truekeys"]["simple_bindings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == "weapon_wheel")
            .unwrap();
        assert_eq!(wheel["custom_fallback"], true);
        assert!(wheel["key"].is_null());

        // Attempting Simple-Mode rebind on diverged pair MUST return 409 Conflict cleanly
        let err = handle(
            "save_truekeys",
            json!({ "simple_rebinds": [{ "id": "weapon_wheel", "key": "Q" }] }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::Conflict);

        // Expert Mode: locate F14 line and generated Space line
        let sections = state["truekeys"]["sections"].as_array().unwrap();
        let native = sections.iter().find(|s| s["name"] == "native").unwrap();
        let f14_line = native["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["key"] == "F14")
            .unwrap()["line_index"]
            .as_u64()
            .unwrap() as usize;
        let gen_line = native["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["in_generated_block"] == true)
            .unwrap()["line_index"]
            .as_u64()
            .unwrap() as usize;

        // Refuses deleting synthetic F14 without force_synthetic
        let f14_err = handle(
            "save_truekeys",
            json!({ "expert_ops": [{ "op": "delete_line", "line_index": f14_line }] }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(f14_err.code, ErrorCode::Conflict);

        // Refuses editing generated block line without force_generated
        let gen_err = handle(
            "save_truekeys",
            json!({ "expert_ops": [{ "op": "update_line", "line_index": gen_line, "key": "Space", "value": "DROP" }] }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(gen_err.code, ErrorCode::Conflict);

        // AddLine in [native] inserts cleanly ABOVE `# >>> generated`
        handle(
            "save_truekeys",
            json!({ "expert_ops": [{ "op": "add_line", "section": "native", "key": "K", "value": "PING" }] }),
            &ctx,
        )
        .unwrap();
        let after = std::fs::read_to_string(&tk_path).unwrap();
        let k_pos = after.find("K = PING\r\n").unwrap();
        let gen_pos = after.find("# >>> generated").unwrap();
        assert!(k_pos < gen_pos, "new [native] line must be inserted before # >>> generated");
    }

    #[test]
    fn conflicts_preview_bindings_live_reload_kerosene_macros_reset_and_capture() {
        let (_tmp, ctx) = setup_fixture();

        // 1. Generic proposed key preview for Key Capture modal (F10 reserved, F12 nofilter, F14 synthetic)
        let f10_rep = handle("check_conflicts", json!({ "proposed": { "key": "F10" } }), &ctx).unwrap();
        assert!(f10_rep["error_count"].as_u64().unwrap() >= 1);
        let f12_rep = handle("check_conflicts", json!({ "proposed": { "key": "F12" } }), &ctx).unwrap();
        assert!(f12_rep["error_count"].as_u64().unwrap() >= 1);
        let f14_rep = handle("check_conflicts", json!({ "proposed": { "key": "F14" } }), &ctx).unwrap();
        assert!(f14_rep["error_count"].as_u64().unwrap() >= 1);
        let tk_prop = handle(
            "check_conflicts",
            json!({ "proposed": { "action_id": "jump", "key": "F10" } }),
            &ctx,
        )
        .unwrap();
        assert!(tk_prop["error_count"].as_u64().unwrap() >= 1);

        // 2. Kerosene keybind.0 macro round-trip + menu_key=none & WASD rejection + WardrobeStudio + vise.ini
        handle(
            "save_mod_hotkeys",
            json!({
                "kerosene": {
                    "pad_combos": { "ghost_pad": "RB+Right" },
                    "keybinds": [
                        {
                            "index": 0,
                            "key_chord": "ctrl+shift+PageUp",
                            "pad_combo": "rb+left",
                            "when": 1,
                            "keep_from_game": 1,
                            "page": "Player",
                            "row": "Heal"
                        }
                    ]
                },
                "wardrobe_studio": { "mouse_zoom": 0, "truekeys_arrows": 2 },
                "vise": { "hide_cursor": true }
            }),
            &ctx,
        )
        .unwrap();

        let ks_text = std::fs::read_to_string(
            ctx.paths.bin_plugins_dir().join("Kerosene").join("settings.ini"),
        )
        .unwrap();
        assert!(ks_text.contains("keybind.0=Ctrl+Shift+Page Up|RB+Left|1|1|Player|Heal"));
        let st_after = handle("get_state", json!({}), &ctx).unwrap();
        assert_eq!(st_after["mod_hotkeys"]["kerosene"]["keybinds"].as_array().unwrap().len(), 1);
        assert_eq!(st_after["mod_hotkeys"]["wardrobe_studio"]["truekeys_arrows"], 2);
        assert_eq!(st_after["mod_hotkeys"]["vise"]["hide_cursor"], true);
        // RB+Right collides with ViceMenu -> warning emitted
        assert!(st_after["conflicts"]["warning_count"].as_u64().unwrap() >= 1);

        // Reject Kerosene menu_key=none and WASD
        assert_eq!(
            handle("save_mod_hotkeys", json!({ "kerosene": { "hotkeys": { "menu_key": "none" } } }), &ctx)
                .unwrap_err()
                .code,
            ErrorCode::Validation
        );
        assert_eq!(
            handle("save_mod_hotkeys", json!({ "kerosene": { "hotkeys": { "clean_key": "W" } } }), &ctx)
                .unwrap_err()
                .code,
            ErrorCode::Validation
        );

        // 3. Bindings live-reload: restart-only keys locked while running, AimSensitivity allowed when active at boot
        handle("switch_kbm_engine", json!({ "target": "hustler" }), &ctx).unwrap();
        ctx.locks.set_test_locked(true, false, true);
        assert_eq!(
            handle(
                "save_bindings",
                json!({ "allow_live_reload": true, "options": { "Prompts": "xbox" } }),
                &ctx,
            )
            .unwrap_err()
            .code,
            ErrorCode::Locked
        );
        handle(
            "save_bindings",
            json!({ "allow_live_reload": true, "options": { "AimSensitivity": "0.002" } }),
            &ctx,
        )
        .unwrap();
        ctx.locks.set_test_locked(false, false, false);

        // 4. Reset controls: truekeys_baseline & truekeys_before_w4 & bindings_default
        handle("save_truekeys", json!({ "mouse": { "sensitivity": "2.5" } }), &ctx).unwrap();
        handle("reset_controls", json!({ "target": "truekeys_baseline" }), &ctx).unwrap();
        assert!(
            std::fs::read_to_string(ctx.paths.bin_truekeys_ini())
                .unwrap()
                .contains("sensitivity = 1.0\r\n")
        );
        std::fs::create_dir_all(ctx.paths.root().join("backups")).unwrap();
        std::fs::write(ctx.paths.legacy_truekeys_before_w4(), b"[options]\r\ntap_ms = 99\r\n").unwrap();
        handle("reset_controls", json!({ "target": "truekeys_before_w4" }), &ctx).unwrap();
        assert!(
            std::fs::read_to_string(ctx.paths.bin_truekeys_ini())
                .unwrap()
                .contains("tap_ms = 99")
        );
        handle("reset_controls", json!({ "target": "bindings_default" }), &ctx).unwrap();
        assert!(
            std::fs::read_to_string(ctx.paths.bindings_ini())
                .unwrap()
                .contains("AimSensitivity = 0.0015")
        );

        // 5. Capture start/stop modes
        for m in ["single_key", "chord", "vk_only", "pad_single", "pad_combo"] {
            let cap = handle("start_capture", json!({ "mode": m }), &ctx).unwrap();
            assert_eq!(cap["capturing"], true);
            assert_eq!(cap["mode"], m);
        }
        assert_eq!(
            handle("start_capture", json!({ "mode": "bogus" }), &ctx)
                .unwrap_err()
                .code,
            ErrorCode::Validation
        );
        assert_eq!(handle("stop_capture", json!({}), &ctx).unwrap()["capturing"], false);
    }

    #[test]
    fn lazy_action_names_and_vk_table_omission_save_payload_memory() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::write(
            root.join("bin").join("truekeys-names-1.txt"),
            "0x001  INPUT_JUMP  0x1111  mapped  x1\r\n0x002  INPUT_SPRINT  0x2222  no mapping\r\n",
        )
        .unwrap();
        let ctx = AppContext::new_for_test(root);

        let lean = handle(
            "get_state",
            json!({ "include_action_names": false, "include_vk_table": false }),
            &ctx,
        )
        .unwrap();
        assert_eq!(lean["truekeys"]["action_names_count"], 2);
        assert_eq!(lean["truekeys"]["action_names"].as_array().unwrap().len(), 0);
        assert!(lean.get("vk_table").is_none());

        let lazy = handle("get_action_names", json!({}), &ctx).unwrap();
        assert_eq!(lazy["action_names_count"], 2);
        assert_eq!(lazy["action_names"].as_array().unwrap().len(), 2);
        assert_eq!(lazy["action_names"][0]["action"], "JUMP");
    }

    #[test]
    fn real_workspace_truekeys_readonly_lossless_and_zero_custom_fallback() {
        // Strictly READ-ONLY verification against H:\GTA6HUST\bin\truekeys.ini if present.
        let real_path = std::path::Path::new(r"H:\GTA6HUST\bin\truekeys.ini");
        if !real_path.is_file() {
            return;
        }
        let bytes = std::fs::read(real_path).unwrap();
        let doc = truekeys::TrueKeysDoc::parse(&bytes);
        // 1. 100% byte-for-byte lossless round-trip!
        assert_eq!(doc.to_bytes(), bytes, "real bin/truekeys.ini must round-trip byte-for-byte");

        // 2. All 25 sections present
        let sections = doc.section_views();
        assert_eq!(sections.len(), 25, "expected 25 sections in stock bin/truekeys.ini");

        // 3. Every single one of the 65 Simple-Mode descriptors resolves cleanly (ZERO false custom_fallback!)
        let simple = doc.evaluate_simple_bindings();
        let failed: Vec<_> = simple
            .iter()
            .filter(|b| b.custom_fallback)
            .map(|b| format!("{}: {:?}", b.id, b.custom_reason))
            .collect();
        assert!(
            failed.is_empty(),
            "Stock bin/truekeys.ini descriptors unexpectedly fell back to Custom: {failed:?}"
        );
    }
}
