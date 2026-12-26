# Internal IPC & Event API Reference

GTA6HUST Launcher routes every UI action through an asynchronous, non-blocking internal RPC dispatcher (`crate::ipc::dispatch::dispatch`) executed on a 4-thread worker pool (`RpcClient`), paired with a thread-safe push event bus (`EventEmitter`).

All commands follow the `<namespace>:<operation>` convention, accept a `serde_json::Value` JSON object, and return `ApiResult<serde_json::Value>`.

---

## Table of Contents

1. [Error Code Catalog (`ErrorCode`)](#1-error-code-catalog-errorcode)
2. [`app:*` — Host Shell, Dialogs & Preferences](#2-app--host-shell-dialogs--preferences)
3. [`launch:*` — Preflight, Setup & Direct Game Execution](#3-launch--preflight-setup--direct-game-execution)
4. [`shaders:*` — Shader Rebuild Studio & PSO Cache](#4-shaders--shader-rebuild-studio--pso-cache)
5. [`graphics:*` — 133-Key Graphics Studio & Presets](#5-graphics--133-key-graphics-studio--presets)
6. [`controls:*` — TrueKeys, Bindings, DualSense, Mod Hotkeys & Capture](#6-controls--truekeys-bindings-dualsense-mod-hotkeys--capture)
7. [`mods:*` — 6-Layer Mod Manager, Installer & Integrity Doctor](#7-mods--6-layer-mod-manager-installer--integrity-doctor)
8. [`runners:*` — Multi-Runner Discovery & Isolated Profiles](#8-runners--multi-runner-discovery--isolated-profiles)
9. [`backups:*` — Snapshot & Backup Vault](#9-backups--snapshot--backup-vault)
10. [`logs:*` — Sanitized Log Inspector & Diagnostic Bundles](#10-logs--sanitized-log-inspector--diagnostic-bundles)
11. [Push Events & Native Host Signals](#11-push-events--native-host-signals)

---

## 1. Error Code Catalog (`ErrorCode`)

Every error serializes as `{ "code": "<SCREAMING_SNAKE_CASE>", "message": "...", "details"?: <Value> }` (`src/ipc/protocol.rs`):

| `ErrorCode` | Typical Meaning & Trigger |
|---|---|
| `LOCKED` | Equivalent to HTTP `423 LOCKED`. Returned whenever a game process (`larp.exe`, `vodka.exe`, `shadermaker.exe`, etc.) or exclusive `playing` lock is active and the operation cannot safely mutate disk (or touches a restart-only key without live-reload eligibility). |
| `VALIDATION` | Missing/malformed parameter, out-of-range numeric bound, forbidden key (e.g. `F5`–`F10` in `bindings.ini`, non-decimal VK in `ViceHook.ini`), protected core binary overwrite, zero-touch path target (`PLAY.cmd`, `source\`, `backups\`), or missing license acceptance. |
| `CONFLICT` | File collision during `mods:commit_install` under `on_conflict = "abort"`, destination collision during `mods:toggle`, diverged paired binding in TrueKeys Simple Mode (`custom_fallback`), or setting `bindings.ini Enabled = 1` while `truekeys.dll` is active. |
| `IO` | Filesystem read/write/rename error, atomic `MoveFileExW` failure, archive I/O failure, or subprocess spawn error. |
| `PREFLIGHT` | Missing prerequisite before launch or setup (`game-dir.txt`, `bin\larp.exe`, `bin\render.pack`, `bin\shadermaker.exe`, VC++ runtime, Agility SDK `D3D12Core.dll` hash mismatch, or `.vmod` `min_vise_version` unmet). |
| `EXTERNAL_GAME_FILES` | Hard read-only `<game-dir>` boundary triggered — e.g. attempting to write inside `<game-dir>`, registering `<game-dir>\game_scarlett_master.exe` as a custom runner, or uninstalling a mod bundle (`Wardrobe Studio`) that owns files inside `<game-dir>`. |
| `NOT_FOUND` | Unknown command/namespace or missing entity (`mod_id`, `runner_id`, `tx_id`, `backup_id`, `preset_id`, log source, or non-existent path). |
| `INTERNAL` | Unexpected JSON serialization or internal state error. |

---

## 2. `app:*` — Host Shell, Dialogs & Preferences

Implemented in `src/ipc/dispatch.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `app:get_bootstrap` | `{}` | `launcher_version`, `root`, `keep`, `game_dir`, `console_tier`, `release_version`, `made_version`, `vise_version`, `game_state`, `prefs`, `dev_ui`, `crash_recovery_note`, `game_art { splash, logo, logo_small }`, `alerts { ngx_dlssnr_marker, ngx_framewarp_marker, lost_with_x, lost_with_s }` | Pure read-only bootstrap snapshot |
| `app:set_dirty` | `{ dirty: bool }` | `{ dirty: bool }` | Syncs `AppContext::dirty` for window close guard |
| `app:confirm_close` | `{ force?: bool, allow?: bool }` | `{ closing: bool }` | Clears dirty flag and emits `HostEvent::ForceClose` when `true` |
| `app:screenshot_ready` | `{}` | `{ ok: true }` | Emits `HostEvent::ScreenshotReady` |
| `app:pick_file` | `{ title?: string, multiple?: bool, directory?: string, filters?: [{ name, extensions: string[] }] }` | `{ path?: string\|null, paths: string[] }` | Opens native Windows Open File dialog (`rfd`) |
| `app:pick_folder` | `{ title?: string, directory?: string }` | `{ path: string\|null }` | Opens native Windows Folder Picker (`rfd`) |
| `app:reveal_in_explorer` | `{ path: string }` | `{ opened: true }` | Launches `explorer.exe /select,<file>` (or opens directory / existing parent) |
| `app:open_path` | `{ path: string }` | `{ opened: true }` | Opens folders/logs/text via Win32 `ShellExecuteW("open")`; **blocks** `.exe`, `.cmd`, `.bat`, `.ps1`, `.vbs`, `.msi`, `.dll`, `.asi`, `.com` (`VALIDATION`) |
| `app:get_prefs` | `{}` | `LauncherPrefs` (`schema`, `env_overrides`, `lock_larp_rr_env`, `graphics_presets`, `ui`) | Read-only (does not create `.launcher\`) |
| `app:save_prefs` | `LauncherPrefs` | `LauncherPrefs` | Atomically persists `.launcher\launcher-prefs.json` |

---

## 3. `launch:*` — Preflight, Setup & Direct Game Execution

Implemented in `src/services/launcher/{mod,preflight,runner,setup}.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `launch:get_preflight` | `{}` | `ready`, `console`, `console_tier`, `game_dir`, `game_dir_ok`, `made_version`, `expected_release`, `made_ok`, `vc_runtime_ok`, `larp_exists`, `hustler_exists`, `hustler_game_dll_exists`, `shadermaker_exists`, `render_pack_exists`, `render_pack_summary`, `pipelines_cache_bytes`, `dstorage_cache_bytes`, `direct3d_ok`, `nvidia_ok`, `dlss_dlls { dlss, dlssd, streamline, dlssnr, latewarp }`, `active_mods { native, plugins, scripts, packages, warnings, updates }`, `series_x_saves`, `series_s_saves`, `last_exit_code`, `last_run_summary`, `crash_markers[]`, `lost_with`, `lost_with_x`, `lost_with_s`, `vise_frame_gen_compat`, `vise_fg_conflict`, `kbm_engine`, `kbm_version`, `bindings_enabled`, `ray_reconstruction`, `dlss_preset`, `rr_preset`, `quick_launch` | Read-only check incl. SHA-256 verification of Agility SDK 1.621.0 `D3D12Core.dll` and all 10 NVIDIA core DLLs |
| `launch:clear_crash_marker` | `{ id?: "dlssnr"\|"framewarp", marker?: string, path?: string }` | `{ removed: bool, path: string }` | `LOCKED` while running; strict 2-marker `%TEMP%` allowlist (`hustler_dlssnr_ngxf18.marker`, `hustler_framewarp_ngxf15.marker`) |
| `launch:set_game_dir` | `{ path: string }` | `{ path, changed, backup_id }` | `LOCKED` while running; requires `game_scarlett_master.exe` & `shaders.rpf` inside `path`; writes CRLF `game-dir.txt` |
| `launch:set_console_tier` | `{ console?: "x"\|"s", tier?: "x"\|"s" }` | `{ console, changed, rays_synced }` | `LOCKED` while running; writes `console.txt` and syncs `rays.txt` strictly from target console's `settings.ini` |
| `launch:fix_vise_fg_compat` | `{}` | `{ path, frame_gen_compat: "safe", changed, backup_id }` | `LOCKED` while running; patches `[vise] frame_gen_compat = safe` in `bin\vise.ini` |
| `launch:run_setup` | `{ fetch_direct3d?: bool, fetch_nvidia?: bool, rebuild_larp?: bool, rebuild_shaders?: bool, licenses_accepted: bool, game_dir?: string, shader_threads?: u32 }` | `{ completed: true, steps: string[] }` | `LOCKED` while running; requires `licenses_accepted: true` when fetching D3D12/NVIDIA; sets `BuildingShaders` lock; streams `setup_progress` + `log_chunk { source: "setup" }` |
| `launch:play` | `{ mode?: "normal"\|"no_native_mods"\|"full_vanilla", console?: "x"\|"s", temp_enable_builtin_kbm?: bool, env_overrides?: map }` | `{ launched: true, pid, runner_id, runner_name, console, mode, interactive_console, play_log }` | `LOCKED` while running; resolves active runner; strips inherited `LARP_*`; honors `EnvPolicy`; rotates `play.log`; acquires `THEIRS\playing` lock (built-in only); streams `log_chunk { source: "play.log" }` |
| `launch:open_play_cmd_setup` | `{}` | `{ opened: true }` | `LOCKED` while running; opens `cmd.exe /k PLAY.cmd setup` in a visible console window |

---

## 4. `shaders:*` — Shader Rebuild Studio & PSO Cache

Implemented in `src/services/shaders/mod.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `shaders:get_status` | `{}` | `shadermaker_exists`, `game_dir`, `shaders_rpf_exists`, `shaders_rpf_bytes`, `render_pack_exists`, `render_pack_bytes`, `render_pack_modified_utc`, `render_pack_backup_exists`, `render_pack_txt_exists`, `manifest_header`, `manifest_program_count`, `manifest_gpu_vendor`, `pso_cache { dir, exists, total_files, total_bytes, pipelines_bin_exists, pipelines_bin_bytes, ready_bin_count, ready_bin_bytes, collected_txt_count, collected_txt_bytes, clearable_files, clearable_bytes, clearable_with_collected_files, clearable_with_collected_bytes }`, `shader_parts_cache { has_resumable_parts, part_files, total_files, total_bytes, work_dir, cache_dir }`, `dstorage_cache_bytes`, `logical_cpus`, `recommended_threads`, `is_building`, `game_running` | Pure read-only telemetry across `bin\render.pack`, `bin\render.pack.txt`, `<game-dir>\shaders.rpf`, `bin\render.making\`, and `<KEEP>\cache\` (`recommended_threads = ceil(logical_cpus / 2)` clamped `1..=256`) |
| `shaders:rebuild` | `{ mode?: "incremental" \| "clean_full", threads?: u32 (1..=256), also_clear_pso_cache?: bool, backup_existing_pack?: bool (default true), game_dir?: string }` | `{ ok, cancelled, mode, threads, backup_restored, backup_removed, parts_removed, pso_cleared_files, pso_cleared_bytes, render_pack_bytes, elapsed_secs }` | `LOCKED` while game or shader build is running; enforces `assert_not_inside_game_dir()`; RAII `GameRunState::BuildingShaders → Idle`; Win32 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`; in `clean_full`, optionally renames `bin\render.pack` → `.bak` (`render.pack.txt` → `.bak`) for automatic restore on cancel/error and clears stale parts (`bin\render.making\` & part files in `cache\`, NEVER deleting `cache\dstorage\`, `cache\pipelines\`, or `cache\images\`); streams `shader_progress` + `log_chunk { source: "shaders" }` |
| `shaders:cancel` | `{}` | `{ cancelled: bool, was_running: bool, backup_restored: bool }` | Signals cancellation, terminates active `shadermaker.exe` Win32 Job Object tree (`TerminateJobObject`), restores `bin\render.pack.bak` & `bin\render.pack.txt.bak` if interrupted mid-write, and clears `BuildingShaders` lock |
| `shaders:clear_pso_cache` | `{ include_collected?: bool }` | `{ files_removed: usize, bytes_freed: u64, include_collected: bool, removed_names: string[] }` | `LOCKED` while running; removes only top-level `pipelines.bin` & `ready-*.bin` (and optionally `collected*.txt`) strictly inside `<KEEP>\cache\pipelines\pc\` (never touches nested subdirs like `fidelity\`, `bin\render.pack`, `cache\dstorage\`, or `<game-dir>`) |

---

## 5. `graphics:*` — 133-Key Graphics Studio & Presets

Implemented in `src/services/graphics/{mod,schema,presets}.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `graphics:get_schema` | `{}` | `total_count` (`133`), `picture_count` (`53`), `untested_count` (`80`), `active_count` (`130`), `graphics_count` (`126`), `dualsense_count` (`4`), `idle_count` (`3`), `native_16_9_resolutions[]`, `root_presets { dlss_preset, rr_preset, rays }`, `settings: SettingMeta[]`, `advanced_env: AdvancedEnvMeta[]` | Static authoritative 133-key schema + 24 curated `LARP_*` env definitions |
| `graphics:get_state` | `{ console?: "x"\|"s" }` | `console`, `active_console`, `settings_ini_path`, `settings_ini_exists`, `values`, `raw_values`, `modified_count`, `root_txt { console, rays, dlss_preset, rr_preset }`, `dlss_dlls`, `vise_frame_gen_compat`, `vise_fg_conflict`, `crash_markers[]`, `lost_with`, `env_locked`, `env_overrides`, `lock_larp_rr_env`, `game_running` | Normalizes legacy `shadow_soft_shadows` (`low/medium/high/ultra` → `%`) while preserving raw values |
| `graphics:apply_changes` | `{ console?: "x"\|"s", patch?: map, dlss_preset?: string, rr_preset?: string, rays?: string, sync_rays_txt?: bool, env_overrides?: map, lock_larp_rr_env?: bool }` | `{ console, ini_changed, applied, rays_synced, backup_ids }` | `LOCKED` while running; rejects `idle` keys (`VALIDATION`); seeds Series S `1920x1080` if absent; patches via `FlatWithSectionHints`; syncs `rays.txt` only when `console == active_console` |
| `graphics:list_presets` | `{}` | `SavedGraphicsPreset[]` | Lists user-saved graphics presets from `launcher-prefs.json` |
| `graphics:save_preset` | `{ name: string, console?: "x"\|"s", include_root_presets?: bool, settings?: map }` | `SavedGraphicsPreset` | Snapshots non-default graphics keys (excluding `idle` & DualSense) + optional root `.txt` presets; replaces same-name preset |
| `graphics:apply_preset` | `{ preset_id?: string, id?: string, console?: "x"\|"s" }` | `{ applied_preset_id, applied_preset_name, console, result }` | `LOCKED` while running; deterministically resets unspecified graphics keys to `default` |
| `graphics:delete_preset` | `{ preset_id?: string, id?: string }` | `{ deleted: string }` | Removes saved preset from `launcher-prefs.json` |
| `graphics:reset_defaults` | `{ console?: "x"\|"s", include_dualsense?: bool, keys?: string[], reset_root_presets?: bool }` | Same as `graphics:apply_changes` | `LOCKED` while running; preserves Series S `resolution = 1920x1080` and skips DualSense keys unless `include_dualsense: true` |

---

## 6. `controls:*` — TrueKeys, Bindings, DualSense, Mod Hotkeys & Capture

Implemented in `src/services/controls/{mod,truekeys,bindings,mod_hotkeys,conflicts,vk_map}.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `controls:get_state` | `{ console?: "x"\|"s" }` | `console`, `arbitration`, `truekeys`, `bindings`, `dualsense`, `mod_hotkeys`, `conflicts`, `vk_table`, `live_reload_status`, `baselines` | Full unified Controls Lab state & live conflict matrix |
| `controls:switch_kbm_engine` | `{ target?: "truekeys"\|"hustler", engine?: "truekeys"\|"hustler" }` | `{ result, arbitration }` | `LOCKED` while running; atomically toggles `bin\mods\truekeys.dll` ↔ `.disabled\` and sets `bindings.ini` `Enabled = 0 \| 1` (+ `vodka = on` in `truekeys.ini`) |
| `controls:save_truekeys` | `{ options?: map, mouse?: map, simple_rebinds?: [{ id, key }], expert_ops?: ExpertOp[], allow_live_reload?: bool, wait_status_ms?: u64 }` | `{ outcome, truekeys_status, truekeys, conflicts }` | Lossless AST write; live-reloadable with `allow_live_reload: true` when `truekeys_loaded_at_boot`; returns `CONFLICT` on diverged Simple-Mode pairs |
| `controls:save_bindings` | `{ options?: map, slots?: map, allow_live_reload?: bool, seed_defaults_if_empty?: bool }` | `{ outcome, bindings, conflicts }` | Rejects `F5`–`F10`; blocks `Enabled`, `NativeAim`, `MenuMouse`, `Prompts` while running; blocks `Enabled=1` if `truekeys.dll` is active (`CONFLICT`) |
| `controls:save_mod_hotkeys` | `{ vicehook?, driving_overhaul?, kerosene?, wardrobe_studio?, nofilter?, vise?, allow_live_reload?: bool }` | `{ result, mod_hotkeys, conflicts }` | Enforces decimal VKs for `ViceHook.ini` & `DrivingOverhaul.ini`, game-closed lock for `Kerosene\settings.ini`, and surgical Luau patching for `nofilter.luau` |
| `controls:save_dualsense` | `{ console?: "x"\|"s", settings?: map, env_overrides?: map }` | `{ settings_outcome, env_overrides_changed, dualsense }` | `LOCKED` while running; writes `ds_*` keys to `settings.ini` (`FlatWithSectionHints`) and validates 16 `LARP_*` input env vars into `launcher-prefs.json` |
| `controls:check_conflicts` | `{ proposed?: { key: string, action_id?: string, bindings_slot?: string } }` | `ConflictReport { error_count, warning_count, info_count, items[] }` | Evaluates either current on-disk state or an in-memory hypothetical key rebind for Key Capture live preview |
| `controls:start_capture` | `{ mode?: "single_key"\|"chord"\|"vk_only"\|"pad_single"\|"pad_combo" }` | `{ capturing: true, mode, rules }` | Activates HWND-only foreground `WM_INPUT` + `WM_APPCOMMAND` + `WM_SYSKEYDOWN` subclass |
| `controls:stop_capture` | `{}` | `{ capturing: false }` | Immediately calls `RIDEV_REMOVE` and disables capture subclass |
| `controls:reset_controls` | `{ target: "truekeys_baseline"\|"truekeys_before_w4"\|"bindings_default", enabled?: bool }` | `{ target, outcome }` | `LOCKED` while running; restores baseline, legacy `backups\truekeys.ini.before-w4.bak`, or embedded `DEFAULT_BINDINGS_INI` |

---

## 7. `mods:*` — 6-Layer Mod Manager, Installer & Integrity Doctor

Implemented in `src/services/mods/{mod,discovery,installer,toggle,vmod,pe_inspect,mod_configs,health,registry}.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `mods:list` | `{}` | `{ schema, last_scanned_utc, mods[], transactions[], summary }` | Pure read-only 6-layer discovery + live NUL-sanitized `vise.log` / `play.log` health |
| `mods:rescan` | `{}` | Same as `mods:list` | Rescans disk and persists `.launcher\mods-registry.json` when idle |
| `mods:get_details` | `{ mod_id: string }` | `{ mod, runtime_health, files[], enabled_dependents[] }` | Per-file on-disk existence, size, and SHA-256 verification (`<= 32 MiB`) |
| `mods:stage_install` | `{ paths: string[] }` | `StagePlan` (`tx_id`, `source_kind`, `mod_id`, `display_name`, `origin`, `loader_kind`, `files[]`, `collisions[]`, `hard_blocks[]`, `pe_classifications[]`, `warnings[]`, `inactive_loader_warnings[]`, `has_blocked_collisions`, `game_running_warning`) | Extracts `.vmod`/`.zip`/`.7z`/folder/loose into `.launcher\staging\<tx_id>\` without touching `bin\`; runs `pelite` PE64 inspection & collision preview |
| `mods:commit_install` | `{ tx_id: string, resolutions?: CommitResolutions \| map, target_overrides?: map, enable_loaders?: string[], enable_inactive_loaders?: string[] }` | `{ installed: true, tx_id, mod, snapshot_id, enabled_loaders }` | `LOCKED` while running; snapshots overwritten files to `.launcher\snapshots\<tx_id>\`; atomic unwind on failure; updates `.vise-mods-manifest.json` for `.vmod` |
| `mods:cancel_install` | `{ tx_id: string }` | `{ cancelled: true, tx_id }` | Cleans up `.launcher\staging\<tx_id>\` |
| `mods:toggle` | `{ mod_id: string, enabled: bool, force_deps?: bool, also_enable_loaders?: string[] }` | `{ applied, changed?, requires_confirmation?, dependent_mods?, mod_id, enabled?, prompt_enable_bindings?, truekeys_bindings_notice?, inactive_loader_warnings?, enabled_loaders?, notes? }` | `LOCKED` while running; transactional move with unwind; uses `.disabled/` or `.launcher\disabled-staging\` (for recursive `stream/` & `textures/`); preserves `.vise-mods-manifest.json` on disable |
| `mods:uninstall` | `{ mod_id: string, remove_user_data?: bool, force_deps?: bool }` | `{ uninstalled, requires_confirmation?, tx_id?, mod_id, snapshot_id?, removed?, preserved?, missing?, prompt_enable_bindings? }` | `LOCKED` while running; hard-blocks VISE Core (`VALIDATION`) and external `<game>` bundles (`EXTERNAL_GAME_FILES`); snapshots removed files for rollback |
| `mods:rollback_tx` | `{ tx_id: string }` | `{ rolled_back: string, ... }` | `LOCKED` while running; reverses an install/update transaction using `.launcher\snapshots\<tx_id>\rollback.json` |
| `mods:get_mod_config` | `{ path?: string, mod_id?: string }` | `{ path, title, exists, format, hot_reload, game_closed_only, has_hotkeys, restart_only_keys, fg_compat_warning, fields, entries, raw, raw_text }` | Supports all 17+ known mod configs + arbitrary safe configs under `bin\` |
| `mods:save_mod_config` | `{ path: string, updates?: [{ section?, key, value }], patch?: map, raw_text?: string, raw?: string, allow_live_reload?: bool }` | `{ path, changed, backup_id, sha256 }` | Enforces strict `423 LOCKED` allowlist + per-key restart-only lock (`mandy-voice.ini`) + `vise.ini` bounds & `ViceHook.ini` decimal VK rules |
| `mods:get_vise_integrity` | `{}` | `ViseIntegrityReport` (`manifest_found`, `bundle_name`, `installed_at_utc`, `vise_version`, `update_available`, `total_files`, `ok_count`, `disabled_count`, `modified_preserved_count`, `modified_unexpected_count`, `missing_count`, `vise_ini_frame_gen_compat`, `vise_ini_max_scripts`, `active_luau_scripts`, `entries[]`) | Read-only SHA-256 verification of all 156 entries in `bin\.vise-install-manifest.json` |

---

## 8. `runners:*` — Multi-Runner Discovery & Isolated Profiles

Implemented in `src/services/runners/{mod,discovery,store}.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `runners:list` | `{ rescan?: bool, include_local_appdata?: bool }` | `{ active_runner_id, active_runner, runners[], last_scan_utc, scan_roots, game_dir }` | Read-only cached shallow scan (never hashes binaries; never creates `.launcher\`) |
| `runners:scan` | `{ include_local_appdata?: bool, extra_dirs?: string[] }` | Same + `{ discovered_count, healthy_count }` | Forces fresh shallow sentinel scan |
| `runners:set_active` | `{ runner_id?: string, id?: string }` | `{ active_runner_id, active_runner, resolved_spec }` | `LOCKED` while running; persists `.launcher\runners.json` and emits `runners_changed` |
| `runners:add_custom` | `{ name, kind?, root_dir?, exe_path, working_dir?, args?, env_overrides?, data_dir_mode?, notes?, tags?, set_active? }` | `{ runner, active_runner_id }` | Rejects `<game-dir>` (`EXTERNAL_GAME_FILES`), `game_scarlett_master.exe`, and `backups/`/`.disabled/` (`VALIDATION`); emits `runners_changed` |
| `runners:update_custom` | `{ id?: string, runner_id?: string, name?, kind?, root_dir?, exe_path?, working_dir?, args?, env_overrides?, data_dir_mode?, notes?, tags? }` | `{ runner, active_runner_id }` | `LOCKED` if editing active runner while running; updates custom entries OR saves `RunnerOverride` on builtin/discovered runners |
| `runners:remove_custom` | `{ id?: string, runner_id?: string }` | `{ removed_id, active_runner_id, active_runner }` | Cannot remove `builtin-hustler`; resets active runner to `builtin-hustler` if removed runner was active |
| `runners:inspect` | `{ id?: string, runner_id?: string, path?: string }` | `{ runner, spec, suggested_custom? }` | Computes **on-demand SHA-256** of executable & companion DLL; `path` mode inspects an unregistered folder/file for auto-fill |
| `runners:get_active_spec` | `{ console?: "x"\|"s" }` | `{ runner, spec: ResolvedRunnerSpec }` | Resolves discrete OS executable, expanded CLI args (`{game_exe}`, `{game_dir}`, `{data_dir}`, `{cache_dir}`, `{console}`, `{runner_root}`), `EnvPolicy`, and lock rules |

---

## 9. `backups:*` — Snapshot & Backup Vault

Implemented in `src/core/backup.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `backups:list` | `{}` | `{ backups: BackupManifest[] }` | Combines `.launcher\backups\`, `.launcher\snapshots\`, `.launcher\baselines\`, and read-only `legacy:truekeys-before-w4` sorted newest-first |
| `backups:create_manual` | `{ reason?: string }` | `{ backup: BackupManifest }` | Creates a pinned (`pinned: true`) multi-file checkpoint of up to 13 key config files |
| `backups:diff_backup` | `{ backup_id: string, rel_path?: string }` | `{ backup_id, diffs: [{ rel_path, identical, backup_sha256, live_sha256, lines }] }` | Computes line-oriented unified diff (`<= 400` lines) between live file and backup |
| `backups:restore_backup` | `{ backup_id: string, rel_path?: string }` | `{ backup_id, restored: [{ rel_path, changed, pre_restore_backup_id }] }` | `LOCKED` while running; creates an automatic pre-restore backup before atomically replacing each file |
| `backups:delete_backup` | `{ backup_id: string }` | `{ deleted: string }` | Rejects `read_only`, `baseline`, and `legacy` backups (`VALIDATION`) |

---

## 10. `logs:*` — Sanitized Log Inspector & Diagnostic Bundles

Implemented in `src/services/logs.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `logs:list_sources` | `{}` | `[{ id, label, path, rel_path, kind, exists, size_bytes }]` | Discovers `play.log`, `play-before.log`, `vise.log`, `crashes.log` (X & S), `render.pack.log`, `truekeys-status.txt`, plus shallow per-mod `*.log` in `bin/`, `bin/mods/`, `bin/plugins/` |
| `logs:read_tail` | `{ source?: string, offset?: usize, limit?: usize, strip_ansi?: bool }` | `{ source, path, exists, lines, total_lines, total_bytes, nul_bytes_stripped, truncated }` | Caps raw tail read at `4 MiB`, `limit` clamped `1..=10000` (default `2000`), strips embedded `\x00` NUL bytes |
| `logs:subscribe_live` | `{ source?: string }` | `{ subscribed: string }` | Spawns 75 ms incremental tailer thread (handles log rotation, 256 KiB carry cap) emitting `log_chunk` |
| `logs:unsubscribe_live` | `{ source?: string }` | `{ unsubscribed: true }` | Stops active live tailer thread deterministically |
| `logs:export_diag_bundle` | `{}` | `{ path, size_bytes, file_count }` | Writes `.launcher\diag-bundle-<UTC>.zip` containing `preflight.json`, sanitized logs, and key configs |

---

## 11. Push Events & Native Host Signals

Delivered over `EventEmitter` (`crossbeam_channel` + `egui::Context::request_repaint()`) and native `eframe` viewport hooks:

| Event / Signal | Payload Shape | Producer | Consumer Behavior |
|---|---|---|---|
| `game_state_changed` | `GameStateSnapshot` (`state`, `pid`, `console_tier`, `lock_holder`, `active_processes[]`, `playing_locked_x`, `playing_locked_s`, `last_exit_code`, `truekeys_loaded_at_boot`, `bindings_active_at_boot`) | `LockMonitor` (adaptive 2000 ms / 500 ms poll & `set_self_run` / `clear_self_run`) | Updates global safety-lock banner, disables/enables mutating controls, refreshes preflight on game exit |
| `log_chunk` | `{ source: string, lines: string[] }` | `runner.rs` (`play.log`), `setup.rs` (`setup`), `shaders/mod.rs` (`shaders`), `logs.rs` (`subscribe_live`) | Batched every 75 ms (`<= 64 KiB`); appends to Live Console Drawer, Setup Wizard, Shader Rebuild Studio, or Diagnostics Log Inspector |
| `setup_progress` | `{ stage: string, message: string, percent: u32, line: null }` | `services::launcher::setup` | Updates License & Setup Wizard progress bar and status label |
| `shader_progress` | `{ stage, message, percent, completed_parts, total_parts, elapsed_secs, running, ok, cancelled }` | `services::shaders` | Drives Shader Rebuild Studio progress bar, elapsed timer, and completion/restore state |
| `runners_changed` | `{ active_runner_id, active_runner, resolved_spec }` | `services::runners` | Immediately updates Launch Hub, sidebar runner badge, and Runners view |
| `key_captured` | `{ vk: u16, scan_code: u16, extended: bool, source: "wm_appcommand"\|"wm_syskeydown"\|"wm_input", mode: string\|null }` | `host::key_capture::HwndKeyCapture` | Routed to `ControlsView` → `KeyCaptureModal` for Mouse4/5, sided modifiers, `F10`, `PrintScreen`, `ScrollLock`, `CapsLock`, `Numpad*` |
| `drag_drop` *(native viewport)* | `egui::DroppedFile` OS paths (`ctx.input(|i| i.raw.dropped_files)`) | `LauncherApp::handle_os_drag_and_drop` | Renders Vice-Noir drop overlay while hovering; queues paths into `pending_mod_drop_paths`, navigates to `Route::Mods`, and opens `ModInstallModal` staging preview |
| `close_requested` *(native viewport)* | `ctx.input(|i| i.viewport().close_requested())` | `LauncherApp::ui` | Cancels close (`ViewportCommand::CancelClose`) and opens `diff_confirm` modal whenever `state.has_any_dirty()` is true; stops `LockMonitor` & log tailers on clean exit |
