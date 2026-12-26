pub mod preflight;
pub mod runner;
pub mod setup;

use crate::core::prefs;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use serde_json::{Value, json};

pub fn handle(op: &str, params: Value, ctx: &AppContext) -> ApiResult<Value> {
    match op {
        "get_preflight" => preflight::get_preflight(ctx),
        "clear_crash_marker" => preflight::clear_crash_marker(params, ctx),
        "set_game_dir" => preflight::set_game_dir(params, ctx),
        "set_console_tier" => preflight::set_console_tier(params, ctx),
        "fix_vise_fg_compat" => preflight::fix_vise_fg_compat(ctx),
        "set_entitlements" => handle_set_entitlements(params, ctx),
        "run_setup" => setup::run_setup(params, ctx),
        "play" => runner::play(params, ctx),
        "open_play_cmd_setup" => runner::open_play_cmd_setup(ctx),
        other => Err(ApiError::not_found(format!(
            "Unknown launch command: launch:{other}"
        ))),
    }
}

fn handle_set_entitlements(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let mut lp = prefs::load_prefs(&ctx.paths);

    if let Some(v) = params
        .get("ultimate_edition_enabled")
        .and_then(|v| v.as_bool())
    {
        lp.entitlements.ultimate_edition_enabled = v;
    }
    if let Some(v) = params.get("pack_9pn4llbr8rch").and_then(|v| v.as_bool()) {
        lp.entitlements.pack_9pn4llbr8rch = v;
    }
    if let Some(v) = params.get("pack_9plvssh8849x").and_then(|v| v.as_bool()) {
        lp.entitlements.pack_9plvssh8849x = v;
    }
    if let Some(arr) = params.get("extra_owned_ids").and_then(|v| v.as_array()) {
        let mut sanitized = Vec::new();
        for item in arr {
            let Some(raw) = item.as_str() else {
                return Err(ApiError::validation(
                    "Each entry in `extra_owned_ids` must be a string",
                ));
            };
            let clean = raw.trim().to_ascii_uppercase();
            if clean.is_empty() {
                continue;
            }
            if !clean
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Err(ApiError::validation(format!(
                    "Invalid store entitlement ID `{raw}` (only ASCII letters, digits, `-`, and `_` are allowed)"
                )));
            }
            if !sanitized.iter().any(|x: &String| x == &clean) {
                sanitized.push(clean);
            }
        }
        lp.entitlements.extra_owned_ids = sanitized;
    }

    prefs::save_prefs(ctx, &lp)?;

    let resolved = lp.entitlements.resolved_larp_owned();
    let env_override = lp.env_overrides.get("LARP_OWNED").cloned();
    Ok(json!({
        "entitlements": lp.entitlements,
        "resolved_larp_owned": resolved,
        "env_override": env_override,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::paths::ConsoleTier;
    use crate::core::prefs::LauncherPrefs;
    use crate::services::launcher::runner::{
        LaunchMode, bootstrap_series_s_if_needed, build_launch_env, copy_saves_if_needed,
        prepare_safe_bindings_ini, rotate_play_log,
    };
    use crate::services::runners::{
        DataDirMode, EnvPolicy, ResolvedRunnerSpec, RunnerKind, RunnerSource,
        resolve_active_runner_for_tier,
    };
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::path::Path;
    use tempfile::TempDir;

    #[test]
    fn build_launch_env_omits_preset_a_and_omits_larp_rr_by_default() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let game = tmp.path().join("GTA6");
        std::fs::create_dir_all(root.join("bin").join("dlss")).unwrap();
        std::fs::create_dir_all(root.join("bin").join("streamline")).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(root.join("game-dir.txt"), format!("{}\r\n", game.display())).unwrap();
        std::fs::write(root.join("dlss-preset.txt"), "a\r\n").unwrap();
        std::fs::write(root.join("rr-preset.txt"), "a\r\n").unwrap();
        std::fs::write(root.join("bin/dlss/nvngx_dlss.dll"), b"dlss").unwrap();
        std::fs::write(root.join("bin/dlss/nvngx_dlssd.dll"), b"dlssd").unwrap();
        std::fs::write(root.join("bin/streamline/sl.interposer.dll"), b"sl").unwrap();

        let ctx = AppContext::new_for_test(root.clone());
        let ini = ctx.paths.settings_ini(ConsoleTier::SeriesX);
        std::fs::create_dir_all(ini.parent().unwrap()).unwrap();
        std::fs::write(&ini, b"[picture]\nray_reconstruction = on\n").unwrap();

        let spec = resolve_active_runner_for_tier(&ctx, ConsoleTier::SeriesX).unwrap();
        let mut prefs = LauncherPrefs::default();
        let env = build_launch_env(
            &ctx.paths,
            &spec,
            &prefs,
            LaunchMode::Normal,
            None,
            &BTreeMap::new(),
        );

        // CRITICAL (#20.2): MUST NEVER pass `"a"` for DLSS/RR presets!
        assert!(!env.contains_key("LARP_DLSS_PRESET"));
        assert!(!env.contains_key("LARP_DLSS_RR_PRESET"));
        // CRITICAL (#20.1): Omit LARP_RR by default so F10 stays unlocked!
        assert!(!env.contains_key("LARP_RR"));
        assert_eq!(env.get("LARP_PC_DLSS").map(String::as_str), Some("1"));
        assert_eq!(env.get("LARP_PC_STREAMLINE").map(String::as_str), Some("1"));
        assert_eq!(env.get("LARP_TILE_HEAP_MB").map(String::as_str), Some("12288"));
        assert_eq!(env.get("LARP_DSTORAGE_CACHE_GB").map(String::as_str), Some("200"));
        assert!(!env.contains_key("LARP_CONSOLE"));

        // Explicit non-"a" presets + lock_larp_rr_env=true emit exact values
        std::fs::write(root.join("dlss-preset.txt"), "m\r\n").unwrap();
        std::fs::write(root.join("rr-preset.txt"), "f\r\n").unwrap();
        prefs.lock_larp_rr_env = true;
        let spec_s = resolve_active_runner_for_tier(&ctx, ConsoleTier::SeriesS).unwrap();
        let env_s = build_launch_env(
            &ctx.paths,
            &spec_s,
            &prefs,
            LaunchMode::NoNativeMods,
            Some(Path::new(r"C:\safe-bindings.ini")),
            &BTreeMap::new(),
        );
        assert_eq!(env_s.get("LARP_CONSOLE").map(String::as_str), Some("series-s"));
        assert_eq!(env_s.get("LARP_DLSS_PRESET").map(String::as_str), Some("m"));
        assert_eq!(env_s.get("LARP_DLSS_RR_PRESET").map(String::as_str), Some("f"));
        // Series S has no settings.ini yet -> effective RR is off
        assert_eq!(env_s.get("LARP_RR").map(String::as_str), Some("off"));
        assert_eq!(env_s.get("LARP_NO_MODS").map(String::as_str), Some("1"));
        assert_eq!(
            env_s.get("LARP_MNK_BINDINGS").map(String::as_str),
            Some(r"C:\safe-bindings.ini")
        );
    }

    #[test]
    fn minimal_plus_overrides_external_runner_never_receives_hustler_cache_or_dlss_vars() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let game = tmp.path().join("GTA6");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(root.join("game-dir.txt"), format!("{}\r\n", game.display())).unwrap();

        let ctx = AppContext::new_for_test(root.clone());
        let vodka_root = tmp.path().join("vodka");
        let ext_spec = ResolvedRunnerSpec {
            runner_id: "discovered-vodka".into(),
            runner_name: "VODKA".into(),
            kind: RunnerKind::Vodka,
            source: RunnerSource::Discovered,
            is_builtin: false,
            uses_hustler_parity: false,
            env_policy: EnvPolicy::MinimalPlusOverrides,
            acquire_hustler_playing_lock: false,
            interactive_console: false,
            scope_notice: Some("External".into()),
            executable: vodka_root.join("vodka.exe"),
            raw_executable: vodka_root.join("vodka.exe"),
            working_dir: vodka_root.clone(),
            args: vec![],
            root_dir: vodka_root.clone(),
            bin_dir: vodka_root.clone(),
            data_dir: vodka_root.join("data"),
            other_data_dir: vodka_root.join("data-series-s"),
            cache_dir: vodka_root.join("cache"),
            logs_dir: ctx.paths.logs_dir(),
            env_overrides: BTreeMap::from([("LARP_CUSTOM_VODKA".into(), "1".into())]),
            data_dir_mode: DataDirMode::RunnerLocal,
            console_tier: ConsoleTier::SeriesX,
            watched_process_name: "vodka.exe".into(),
            supports_no_native_mods: false,
            supports_full_vanilla_swap: false,
            warnings: vec![],
        };

        let env = build_launch_env(
            &ctx.paths,
            &ext_spec,
            &LauncherPrefs::default(),
            LaunchMode::Normal,
            None,
            &BTreeMap::new(),
        );
        assert_eq!(
            env.get("LARP_GAME_DIR").map(String::as_str),
            Some(game.display().to_string().as_str())
        );
        assert_eq!(env.get("LARP_CUSTOM_VODKA").map(String::as_str), Some("1"));
        // Must NOT leak Hustler's cache/data/tile-heap/DLSS vars to external VODKA runner!
        assert!(!env.contains_key("LARP_DATA_DIR"));
        assert!(!env.contains_key("LARP_CACHE_DIR"));
        assert!(!env.contains_key("LARP_TILE_HEAP_MB"));
        assert!(!env.contains_key("LARP_PC_DLSS"));
    }

    #[test]
    fn vise_fg_conflict_detection_and_one_click_fix() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let ctx = AppContext::new_for_test(root.clone());

        let ini = ctx.paths.settings_ini(ConsoleTier::SeriesX);
        std::fs::create_dir_all(ini.parent().unwrap()).unwrap();
        std::fs::write(&ini, b"[picture]\nframe_generation = 3x\n").unwrap();

        let vise = ctx.paths.bin_vise_ini();
        std::fs::create_dir_all(vise.parent().unwrap()).unwrap();
        std::fs::write(
            &vise,
            b"[vise]\nenable_overlay = true\nframe_gen_compat = off\n[luau]\nmax_scripts = 64\n",
        )
        .unwrap();

        let pf = handle("get_preflight", json!({}), &ctx).unwrap();
        assert_eq!(pf["vise_fg_conflict"], true);

        handle("fix_vise_fg_compat", json!({}), &ctx).unwrap();
        let disk = std::fs::read_to_string(&vise).unwrap();
        assert!(disk.contains("frame_gen_compat = safe"));
        assert!(disk.contains("max_scripts = 64"));

        let pf2 = handle("get_preflight", json!({}), &ctx).unwrap();
        assert_eq!(pf2["vise_fg_conflict"], false);
    }

    #[test]
    fn series_s_bootstrap_save_copy_safe_bindings_and_log_rotation() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let ctx = AppContext::new_for_test(root.clone());

        // First-run atomic save copy X -> S
        let x_title = ctx.paths.title_dir(ConsoleTier::SeriesX);
        let s_title = ctx.paths.title_dir(ConsoleTier::SeriesS);
        std::fs::create_dir_all(x_title.join("saves/slot1")).unwrap();
        std::fs::create_dir_all(&s_title).unwrap();
        std::fs::write(x_title.join("saves/slot1/save.bin"), b"save-data").unwrap();

        assert!(copy_saves_if_needed(&ctx.paths, &s_title, &x_title).unwrap());
        assert_eq!(
            std::fs::read(s_title.join("saves/slot1/save.bin")).unwrap(),
            b"save-data"
        );
        // Second call is a no-op
        assert!(!copy_saves_if_needed(&ctx.paths, &s_title, &x_title).unwrap());

        // Series S 1080p bootstrap
        assert!(bootstrap_series_s_if_needed(&ctx, ConsoleTier::SeriesS).unwrap());
        assert!(
            std::fs::read_to_string(ctx.paths.settings_ini(ConsoleTier::SeriesS))
                .unwrap()
                .contains("resolution = 1920x1080")
        );

        // Zero-mutation safe bindings
        std::fs::write(ctx.paths.bindings_ini(), b"Enabled = 0  # truekeys\r\n").unwrap();
        let safe = prepare_safe_bindings_ini(&ctx).unwrap();
        assert!(std::fs::read_to_string(&safe).unwrap().contains("Enabled = 1"));
        // Root bindings.ini completely untouched!
        assert_eq!(
            std::fs::read_to_string(ctx.paths.bindings_ini()).unwrap(),
            "Enabled = 0  # truekeys\r\n"
        );

        // Log rotation
        let logs = ctx.paths.logs_dir();
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("play.log"), b"old-run").unwrap();
        rotate_play_log(&logs).unwrap();
        assert!(!logs.join("play.log").exists());
        assert_eq!(std::fs::read(logs.join("play-before.log")).unwrap(), b"old-run");
    }

    #[test]
    fn set_console_tier_syncs_rays_from_target_console_only() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let ctx = AppContext::new_for_test(root.clone());

        let x_ini = ctx.paths.settings_ini(ConsoleTier::SeriesX);
        let s_ini = ctx.paths.settings_ini(ConsoleTier::SeriesS);
        std::fs::create_dir_all(x_ini.parent().unwrap()).unwrap();
        std::fs::create_dir_all(s_ini.parent().unwrap()).unwrap();
        std::fs::write(&x_ini, b"[picture]\nray_reconstruction = on\n").unwrap();
        std::fs::write(&s_ini, b"[picture]\nray_reconstruction = off\n").unwrap();

        let res_s = handle("set_console_tier", json!({ "console": "s" }), &ctx).unwrap();
        assert_eq!(res_s["rays_synced"], "n");
        assert_eq!(std::fs::read_to_string(ctx.paths.rays_txt()).unwrap(), "n\r\n");
        // Series X settings.ini stayed untouched!
        assert!(std::fs::read_to_string(&x_ini).unwrap().contains("ray_reconstruction = on"));

        let res_x = handle("set_console_tier", json!({ "console": "x" }), &ctx).unwrap();
        assert_eq!(res_x["rays_synced"], "y");
        assert_eq!(std::fs::read_to_string(ctx.paths.rays_txt()).unwrap(), "y\r\n");
    }

    #[test]
    fn clear_crash_marker_enforces_strict_allowlist_and_setup_requires_license() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let ctx = AppContext::new_for_test(root);

        let err = handle(
            "clear_crash_marker",
            json!({ "marker": "..\\..\\Windows\\win.ini" }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err.code, crate::ipc::protocol::ErrorCode::Validation);

        let setup_err = handle(
            "run_setup",
            json!({
                "fetch_direct3d": true,
                "licenses_accepted": false,
                "game_dir": "C:\\fake"
            }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(setup_err.code, crate::ipc::protocol::ErrorCode::Validation);
        assert!(setup_err.message.to_lowercase().contains("license"));
    }

    #[test]
    fn entitlements_resolved_larp_owned_and_runner_omission_work() {
        use crate::core::prefs::EntitlementPrefs;

        // 1. Default matches PLAY.cmd:213 parity verbatim
        let mut ent = EntitlementPrefs::default();
        assert_eq!(
            ent.resolved_larp_owned().as_deref(),
            Some("9PN4LLBR8RCH,9PLVSSH8849X")
        );

        // 2. Ultimate Edition OFF omits both built-in packs -> None (Standard Edition)
        ent.ultimate_edition_enabled = false;
        assert_eq!(ent.resolved_larp_owned(), None);

        // 3. Individual packs toggled under Ultimate Edition ON
        ent.ultimate_edition_enabled = true;
        ent.pack_9pn4llbr8rch = true;
        ent.pack_9plvssh8849x = false;
        assert_eq!(ent.resolved_larp_owned().as_deref(), Some("9PN4LLBR8RCH"));

        ent.pack_9pn4llbr8rch = false;
        ent.pack_9plvssh8849x = true;
        assert_eq!(ent.resolved_larp_owned().as_deref(), Some("9PLVSSH8849X"));

        ent.pack_9plvssh8849x = false;
        assert_eq!(ent.resolved_larp_owned(), None);

        // 4. Extra custom store IDs (trimmed, uppercased, deduplicated)
        ent.pack_9pn4llbr8rch = true;
        ent.extra_owned_ids = vec![
            " 9pcustom001 ".to_string(),
            "9PN4LLBR8RCH".to_string(),
            "9pcustom001".to_string(),
            "9PEXTRA_02".to_string(),
        ];
        assert_eq!(
            ent.resolved_larp_owned().as_deref(),
            Some("9PN4LLBR8RCH,9PCUSTOM001,9PEXTRA_02")
        );

        // 5. IPC launch:set_entitlements + runner.rs build_launch_env integration
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let game = tmp.path().join("GTA6");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(root.join("game-dir.txt"), format!("{}\r\n", game.display())).unwrap();
        let ctx = AppContext::new_for_test(root.clone());
        let spec = resolve_active_runner_for_tier(&ctx, ConsoleTier::SeriesX).unwrap();

        // Default emits LARP_OWNED
        let default_prefs = prefs::load_prefs(&ctx.paths);
        let env_default = build_launch_env(
            &ctx.paths,
            &spec,
            &default_prefs,
            LaunchMode::Normal,
            None,
            &BTreeMap::new(),
        );
        assert_eq!(
            env_default.get("LARP_OWNED").map(String::as_str),
            Some("9PN4LLBR8RCH,9PLVSSH8849X")
        );

        // Turn Ultimate Edition OFF via IPC -> LARP_OWNED omitted cleanly!
        let res = handle(
            "set_entitlements",
            json!({ "ultimate_edition_enabled": false }),
            &ctx,
        )
        .unwrap();
        assert!(res["resolved_larp_owned"].is_null());
        let updated_prefs = prefs::load_prefs(&ctx.paths);
        let env_standard = build_launch_env(
            &ctx.paths,
            &spec,
            &updated_prefs,
            LaunchMode::Normal,
            None,
            &BTreeMap::new(),
        );
        assert!(!env_standard.contains_key("LARP_OWNED"));

        // Explicit env_overrides["LARP_OWNED"] still wins if set
        let mut override_prefs = updated_prefs.clone();
        override_prefs
            .env_overrides
            .insert("LARP_OWNED".to_string(), "9PMANUAL999".to_string());
        let env_manual = build_launch_env(
            &ctx.paths,
            &spec,
            &override_prefs,
            LaunchMode::Normal,
            None,
            &BTreeMap::new(),
        );
        assert_eq!(
            env_manual.get("LARP_OWNED").map(String::as_str),
            Some("9PMANUAL999")
        );

        // Invalid extra ID rejected with Validation error
        let bad = handle(
            "set_entitlements",
            json!({ "extra_owned_ids": ["BAD,ID"] }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(bad.code, crate::ipc::protocol::ErrorCode::Validation);
    }
}
