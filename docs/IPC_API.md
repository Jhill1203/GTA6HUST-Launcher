# Internal IPC & Event API Reference (`v1.2.0`)

GTA6HUST Launcher routes every UI action through an asynchronous, non-blocking internal RPC dispatcher (`crate::ipc::dispatch::dispatch`) executed on a 4-thread worker pool (`RpcClient`), paired with a thread-safe push event bus (`EventEmitter`).

All commands follow the `<namespace>:<operation>` convention across **14 namespaces**, accept a `serde_json::Value` JSON object, and return `ApiResult<serde_json::Value>`.

---

## Table of Contents

1. [Error Code Catalog (`ErrorCode`)](#1-error-code-catalog-errorcode)
2. [`app:*` — Host Shell, Dialogs & Preferences](#2-app--host-shell-dialogs--preferences)
3. [`launch:*` — Preflight, Entitlements, Setup & Direct Execution](#3-launch--preflight-entitlements-setup--direct-execution)
4. [`shaders:*` — Shader Rebuild Studio & PSO Cache](#4-shaders--shader-rebuild-studio--pso-cache)
5. [`monitors:*` — Multi-Monitor Topology & Live Window Swap](#5-monitors--multi-monitor-topology--live-window-swap)
6. [`graphics:*` — 138-Key Graphics Studio, Presets & Ultrawide/HUD](#6-graphics--138-key-graphics-studio-presets--ultrawidehud)
7. [`controls:*` — TrueKeys, Bindings, DualSense, Mod Hotkeys & Capture](#7-controls--truekeys-bindings-dualsense-mod-hotkeys--capture)
8. [`mods:*` — 6-Layer Mod Manager, Updates, Guides & Integrity Doctor](#8-mods--6-layer-mod-manager-updates-guides--integrity-doctor)
9. [`runners:*` — Multi-Runner Discovery, Isolation & Secure Downloader](#9-runners--multi-runner-discovery-isolation--secure-downloader)
10. [`saves:*` — Binary Slot Inspector, Atomic ZIP Vault & Custom Folders](#10-saves--binary-slot-inspector-atomic-zip-vault--custom-folders)
11. [`portwatch:*` — PortWatch VI Live Tracker & Diff Scheduler](#11-portwatch--portwatch-vi-live-tracker--diff-scheduler)
12. [`settings:*` & `accessibility:*` — Themes, Discord, Updater, Finder & WCAG Suite](#12-settings--accessibility--themes-discord-updater-finder--wcag-suite)
13. [`backups:*` — Snapshot & Backup Vault](#13-backups--snapshot--backup-vault)
14. [`logs:*` — Sanitized Log Inspector & Diagnostic Bundles](#14-logs--sanitized-log-inspector--diagnostic-bundles)
15. [Push Events & Native Host Signals](#15-push-events--native-host-signals)

---

## 1. Error Code Catalog (`ErrorCode`)

Every error serializes as `{ "code": "<SCREAMING_SNAKE_CASE>", "message": "...", "details"?: <Value> }` (`src/ipc/protocol.rs`):

| `ErrorCode` | Typical Meaning & Trigger |
|---|---|
| `LOCKED` | Equivalent to HTTP `423 LOCKED`. Returned whenever a game process (`larp.exe`, `larp`, `vodka.exe`, `shadermaker.exe`, etc.) or exclusive `playing` lock is active and the operation cannot safely mutate disk (e.g., configs, saves, self-updater, shaders, runners). Accessibility & theme prefs use `WritePolicy::internal_state` and stay unlocked. |
| `VALIDATION` | Missing/malformed parameter, out-of-range numeric bound, forbidden key (`F5`–`F10` in `bindings.ini`, non-decimal VK in `ViceHook.ini`), attempt to delete a built-in preset/theme, missing `permission_granted: true` on drive scan, invalid theme JSON/color, SSRF-blocked URL, protected core binary overwrite, zero-touch path target (`PLAY.cmd`, `source\`, `backups\`), or missing license acceptance. |
| `CONFLICT` | File collision during `mods:commit_install` (`on_conflict = "abort"`), destination collision during `mods:toggle`, diverged paired binding in TrueKeys Simple Mode (`custom_fallback`), overlapping Series X/S custom save directories, or setting `bindings.ini Enabled = 1` while `truekeys.dll` is active. |
| `IO` | Filesystem read/write/rename/junction error, `MoveFileExW` failure, archive/network I/O failure, SHA-256 verification mismatch, or subprocess spawn error. |
| `PREFLIGHT` | Missing prerequisite before launch or setup (`game-dir.txt`, `bin\larp.exe`, `bin\render.pack`, `bin\shadermaker.exe`, VC++ runtime, Agility SDK `D3D12Core.dll` hash mismatch, or `.vmod` `min_vise_version` unmet). |
| `EXTERNAL_GAME_FILES` | Hard read-only `<game-dir>` boundary triggered — e.g. attempting to write, extract, create a save junction inside `<game-dir>`, register `<game-dir>\game_scarlett_master.exe` as a runner/override, or uninstall a mod bundle (`Wardrobe Studio`) owning files inside `<game-dir>`. |
| `NOT_FOUND` | Unknown command/namespace or missing entity (`mod_id`, `runner_id`, `tx_id`, `backup_id`, `preset_id`, `theme_id`, log source, or non-existent path). |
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
| `app:pick_file` | `{ title?: string, multiple?: bool, directory?: string, filters?: [{ name, extensions: string[] }] }` | `{ path?: string\|null, paths: string[] }` | Opens native OS Open File dialog (`rfd`) |
| `app:pick_folder` | `{ title?: string, directory?: string }` | `{ path: string\|null }` | Opens native OS Folder Picker (`rfd`) |
| `app:reveal_in_explorer` | `{ path: string }` | `{ opened: true }` | Opens `explorer.exe /select,<file>` on Windows or `xdg-open <parent>` on Linux |
| `app:open_path` | `{ path: string }` | `{ opened: true }` | Opens folders/text/logs/docs via `ShellExecuteW` (Win) or `xdg-open` (Linux); **blocks** executables & scripts (`.exe`, `.cmd`, `.bat`, `.ps1`, `.vbs`, `.msi`, `.dll`, `.asi`, `.com`, `.sh`, `.bash`, `.zsh`, `.fish`, `.appimage`, `.desktop`, `.run`, `.so`, `.py`, `.pl`, `.rb`, plus executable POSIX mode bits on non-doc files) |
| `app:get_prefs` | `{}` | `LauncherPrefs` | Read-only (never creates `.launcher\`) |
| `app:save_prefs` | `LauncherPrefs` | `LauncherPrefs` | Atomically persists `.launcher\launcher-prefs.json` |

---

## 3. `launch:*` — Preflight, Entitlements, Setup & Direct Execution

Implemented in `src/services/launcher/{mod,preflight,runner,setup}.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `launch:get_preflight` | `{}` | `ready`, `console`, `console_tier`, `game_dir`, `game_dir_ok`, `made_version`, `expected_release`, `made_ok`, `vc_runtime_ok`, `larp_exists`, `hustler_exists`, `hustler_game_dll_exists`, `shadermaker_exists`, `render_pack_exists`, `render_pack_summary`, `pipelines_cache_bytes`, `dstorage_cache_bytes`, `direct3d_ok`, `nvidia_ok`, `dlss_dlls`, `active_mods`, `series_x_saves`, `series_s_saves`, `last_exit_code`, `last_run_summary`, `crash_markers[]`, `lost_with`, `lost_with_x`, `lost_with_s`, `vise_frame_gen_compat`, `vise_fg_conflict`, `kbm_engine`, `kbm_version`, `bindings_enabled`, `ray_reconstruction`, `dlss_preset`, `rr_preset`, `active_preset_id`, `entitlements`, `resolved_larp_owned`, `quick_launch` | Read-only check incl. SHA-256 verification of Agility SDK 1.621.0 `D3D12Core.dll` and 10 NVIDIA core DLLs; preserves NTFS junctions / POSIX symlinks in save dirs |
| `launch:clear_crash_marker` | `{ id?: "dlssnr"\|"framewarp", marker?: string, path?: string }` | `{ removed: bool, path: string }` | `LOCKED` while running; strict 2-marker allowlist (`hustler_dlssnr_ngxf18.marker`, `hustler_framewarp_ngxf15.marker`) |
| `launch:set_game_dir` | `{ path: string }` | `{ path, changed, backup_id }` | `LOCKED` while running; requires `game_scarlett_master.exe` & `shaders.rpf`; writes CRLF `game-dir.txt` |
| `launch:set_console_tier` | `{ console?: "x"\|"s", tier?: "x"\|"s" }` | `{ console, changed, rays_synced }` | `LOCKED` while running; writes `console.txt` and syncs `rays.txt` strictly from target console's `settings.ini` |
| `launch:fix_vise_fg_compat` | `{}` | `{ path, frame_gen_compat: "safe", changed, backup_id }` | `LOCKED` while running; patches `[vise] frame_gen_compat = safe` in `bin\vise.ini` |
| `launch:set_entitlements` | `{ ultimate_edition_enabled?: bool, pack_9pn4llbr8rch?: bool, pack_9plvssh8849x?: bool, extra_owned_ids?: string[] }` | `{ entitlements: EntitlementPrefs, resolved_larp_owned: string\|null, env_override: string\|null }` | Persists via `WritePolicy::internal_state`; validates ASCII `[A-Z0-9-_]` store IDs |
| `launch:run_setup` | `{ fetch_direct3d?: bool, fetch_nvidia?: bool, rebuild_larp?: bool, rebuild_shaders?: bool, licenses_accepted: bool, game_dir?: string, shader_threads?: u32 }` | `{ completed: true, steps: string[] }` | `LOCKED` while running; requires `licenses_accepted: true` for D3D12/NVIDIA; streams `setup_progress` + `log_chunk { source: "setup" }` |
| `launch:play` | `{ mode?: "normal"\|"no_native_mods"\|"full_vanilla", console?: "x"\|"s", temp_enable_builtin_kbm?: bool, env_overrides?: map }` | `{ launched: true, pid, runner_id, runner_name, console, mode, interactive_console, play_log }` | `LOCKED` while running; enforces `EnvPolicy`, `LARP_OWNED` entitlements, strips `LARP_DLSS_*=a`, acquires playing lock, spawns 30s `"game-monitor-snap"` watcher if non-primary monitor selected, auto-wraps `.exe` via `umu-run`/Proton/Wine on Linux |
| `launch:open_play_cmd_setup` | `{}` | `{ opened: true }` | `LOCKED` while running; opens `cmd.exe /k PLAY.cmd setup` on Windows |

---

## 4. `shaders:*` — Shader Rebuild Studio & PSO Cache

Implemented in `src/services/shaders/mod.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `shaders:get_status` | `{}` | `shadermaker_exists`, `game_dir`, `shaders_rpf_exists`, `shaders_rpf_bytes`, `render_pack_exists`, `render_pack_bytes`, `render_pack_modified_utc`, `render_pack_backup_exists`, `render_pack_txt_exists`, `manifest_header`, `manifest_program_count`, `manifest_gpu_vendor`, `pso_cache { ... }`, `shader_parts_cache { ... }`, `dstorage_cache_bytes`, `logical_cpus`, `recommended_threads`, `is_building`, `game_running` | Pure read-only telemetry (`recommended_threads = ceil(logical_cpus / 2)`) |
| `shaders:rebuild` | `{ mode?: "incremental" \| "clean_full", threads?: u32 (1..=256), also_clear_pso_cache?: bool, backup_existing_pack?: bool (default true), game_dir?: string }` | `{ ok, cancelled, mode, threads, backup_restored, backup_removed, parts_removed, pso_cleared_files, pso_cleared_bytes, render_pack_bytes, elapsed_secs }` | `LOCKED` while running; Win32 Job Object (`KILL_ON_JOB_CLOSE`) / Linux `setpgid`; auto-backups `render.pack` → `.bak` in `clean_full`; preserves `cache\dstorage\`; streams `shader_progress` + `log_chunk { source: "shaders" }` |
| `shaders:cancel` | `{}` | `{ cancelled: bool, was_running: bool, backup_restored: bool }` | Terminates compiler tree (`TerminateJobObject` / `kill(-pgid)`) and restores `.bak` if interrupted |
| `shaders:clear_pso_cache` | `{ include_collected?: bool }` | `{ files_removed, bytes_freed, include_collected, removed_names[] }` | `LOCKED` while running; removes only top-level `pipelines.bin`, `ready-*.bin` (and optional `collected*.txt`) strictly inside `<KEEP>\cache\pipelines\pc\` |

---

## 5. `monitors:*` — Multi-Monitor Topology & Live Window Swap

Implemented in `src/services/monitors/mod.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `monitors:list` | `{}` | `{ monitors: MonitorInfo[], count, multi_monitor, target_game_monitor, effective_target_device, launcher_monitor_device, live_game_running, live_game_monitor, live_game_hwnd, native_env_support: false, strategy, detail }` | Enumerates attached displays (Win32 `EnumDisplayMonitors` + `EnumDisplaySettingsW`; Linux `xrandr` → `wlr-randr` → `/sys/class/drm`) and detects any live game window |
| `monitors:set_game_monitor` | `{ device_name: string \| null }` | Full monitor state payload + `{ target_game_monitor }` | `WritePolicy::internal_state` (safe while running); `null`/`""` resets to Primary/Auto; emits `monitors_changed` |
| `monitors:swap_game_monitor` | `{ also_move_live?: bool }` | Full monitor state payload + `{ swapped_to, live_move_outcome? }` | Cycles `target_game_monitor` to the next attached display; when `also_move_live` is true and game is running, moves the live game HWND immediately; emits `monitors_changed` |
| `monitors:move_live_game` | `{ device_name?: string, swap_next?: bool }` | `{ outcome: MoveWindowOutcome, ...monitor_state }` | Moves live game window via `SetWindowPos` (triggering Hustler's `WM_WINDOWPOSCHANGED` borderless cover & refresh-rate sync); emits `monitors_changed` |
| `monitors:move_launcher_window` | `{ device_name?: string, swap_next?: bool }` | `{ outcome: MoveWindowOutcome, ...monitor_state }` | Moves launcher's own native window to the chosen or next monitor; emits `monitors_changed` |

---

## 6. `graphics:*` — 138-Key Graphics Studio, Presets & Ultrawide/HUD

Implemented in `src/services/graphics/{mod,schema,presets}.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `graphics:get_schema` | `{}` | `total_count` (`138`), `picture_count` (`58`), `untested_count` (`80`), `active_count` (`135`), `graphics_count` (`131`), `dualsense_count` (`4`), `idle_count` (`3`), `native_16_9_resolutions[]`, `root_presets`, `settings: SettingMeta[]` (incl. `default_label` & 10 `[untested]` sections), `advanced_env: AdvancedEnvMeta[]` | Authoritative 138-key schema incl. `hud_scale`, `safezone_min_x`, `safezone_min_y`, `fov_scale`, `loading_art` |
| `graphics:get_state` | `{ console?: "x"\|"s" }` | `console`, `active_console`, `settings_ini_path`, `settings_ini_exists`, `values`, `raw_values`, `modified_count`, `active_preset_id`, `root_txt`, `dlss_dlls`, `vise_frame_gen_compat`, `vise_fg_conflict`, `ultrawide_conflicts[]`, `crash_markers[]`, `lost_with`, `env_locked`, `env_overrides`, `lock_larp_rr_env`, `game_running` | Detects active built-in or custom preset (`active_preset_id`) and legacy ultrawide DLL conflicts (`ultrawide_conflicts`) |
| `graphics:apply_changes` | `{ console?: "x"\|"s", patch?: map, dlss_preset?: string, rr_preset?: string, rays?: string, sync_rays_txt?: bool, env_overrides?: map, lock_larp_rr_env?: bool }` | `{ console, ini_changed, applied, rays_synced, backup_ids }` | `LOCKED` while running; rejects `idle` keys; validates custom `WxH` resolutions & Tier 2 HUD/Safezone/FOV bounds; patches via `FlatWithSectionHints`; syncs `rays.txt` strictly for active console |
| `graphics:list_presets` | `{ console?: "x"\|"s" }` | `{ console, active_preset_id, presets: GraphicsPresetItem[] }` | Returns the 4 immutable built-ins (`builtin:series_s`, `builtin:series_x`, `builtin:ps5`, `builtin:ps5_pro`) plus user `Custom` presets |
| `graphics:save_preset` | `{ name: string, console?: "x"\|"s", include_root_presets?: bool, settings?: map }` | `SavedGraphicsPreset` | Snapshots non-default graphics keys + optional root `.txt` presets |
| `graphics:apply_preset` | `{ preset_id?: string, id?: string, console?: "x"\|"s", apply_ps5_env?: bool }` | `{ applied_preset_id, applied_preset_name, console, result }` | `LOCKED` while running; applies built-in (incl. DualSense `ds_*` and optional PS5 `LARP_*` env flags when `apply_ps5_env: true`) or custom preset deterministically |
| `graphics:delete_preset` | `{ preset_id?: string, id?: string }` | `{ deleted: string }` | Rejects deleting built-in presets (`VALIDATION`) |
| `graphics:reset_defaults` | `{ console?: "x"\|"s", include_dualsense?: bool, keys?: string[], reset_root_presets?: bool }` | Same as `graphics:apply_changes` | `LOCKED` while running; preserves Series S `resolution = 1920x1080` and skips DualSense unless `include_dualsense: true` |

---

## 7. `controls:*` — TrueKeys, Bindings, DualSense, Mod Hotkeys & Capture

Implemented in `src/services/controls/{mod,truekeys,bindings,mod_hotkeys,conflicts,vk_map}.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `controls:get_state` | `{ console?: "x"\|"s", include_action_names?: bool (default true), include_vk_table?: bool (default false) }` | `console`, `arbitration`, `truekeys`, `bindings`, `dualsense`, `mod_hotkeys`, `conflicts`, `vk_table?`, `live_reload_status`, `baselines` | Lazy VK table (`include_vk_table: false` default reduces RAM/serialization overhead) |
| `controls:get_action_names` | `{}` | `{ action_names_count, action_names: string[] }` | Lazy-loads `bin\truekeys-names-1.txt` on demand for Expert Mode autocomplete |
| `controls:switch_kbm_engine` | `{ target?: "truekeys"\|"hustler", engine?: "truekeys"\|"hustler" }` | `{ result, arbitration }` | `LOCKED` while running; toggles `truekeys.dll` ↔ `.disabled\` & `bindings.ini Enabled = 0 \| 1` |
| `controls:save_truekeys` | `{ options?, mouse?, simple_rebinds?, expert_ops?, allow_live_reload?, wait_status_ms? }` | `{ outcome, truekeys_status, truekeys, conflicts }` | Lossless AST write; live-reloadable when `truekeys_loaded_at_boot` + `allow_live_reload: true` |
| `controls:save_bindings` | `{ options?, slots?, allow_live_reload?, seed_defaults_if_empty? }` | `{ outcome, bindings, conflicts }` | Blocks `F5`–`F10`, restart-only keys while running, and `Enabled=1` with active TrueKeys |
| `controls:save_mod_hotkeys` | `{ vicehook?, driving_overhaul?, kerosene?, wardrobe_studio?, nofilter?, vise?, allow_live_reload? }` | `{ result, mod_hotkeys, conflicts }` | Enforces decimal VKs (`ViceHook.ini`, `DrivingOverhaul.ini`), game-closed lock (`Kerosene`), surgical Luau patch (`nofilter.luau`) |
| `controls:save_dualsense` | `{ console?: "x"\|"s", settings?, env_overrides? }` | `{ settings_outcome, env_overrides_changed, dualsense }` | `LOCKED` while running; writes `ds_*` to `settings.ini` and 16 `LARP_*` input env vars |
| `controls:check_conflicts` | `{ proposed?: { key, action_id?, bindings_slot? } }` | `ConflictReport { error_count, warning_count, info_count, items[] }` | Live conflict preview for Key Capture modal |
| `controls:start_capture` / `stop_capture` | `{ mode?: "single_key"\|"chord"\|"vk_only"\|"pad_single"\|"pad_combo" }` / `{}` | `{ capturing: bool, ... }` | Foreground-only HWND `WM_INPUT` + `WM_APPCOMMAND` + `WM_SYSKEYDOWN` (zero global hooks) |
| `controls:reset_controls` | `{ target: "truekeys_baseline"\|"truekeys_before_w4"\|"bindings_default", enabled?: bool }` | `{ target, outcome }` | `LOCKED` while running |

---

## 8. `mods:*` — 6-Layer Mod Manager, Updates, Guides & Integrity Doctor

Implemented in `src/services/mods/{mod,discovery,installer,toggle,vmod,pe_inspect,mod_configs,health,registry,updates,usage_guides}.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `mods:list` / `mods:rescan` | `{}` | `{ schema, last_scanned_utc, mods[], transactions[], summary, online_updates_enabled }` | Read-only 6-layer discovery + NUL-sanitized health; `rescan` persists `.launcher\mods-registry.json` when idle |
| `mods:get_details` | `{ mod_id: string }` | `{ mod, runtime_health, files[], enabled_dependents[], usage_guide, effective_update_source, online_update }` | Includes curated/extracted usage guide & cached update info |
| `mods:stage_install` | `{ paths: string[] }` | `StagePlan` (`tx_id`, `files[]`, `collisions[]`, `hard_blocks[]`, `pe_classifications[]`, `inactive_loader_warnings[]`, ...) | Stages `.vmod`/`.zip`/`.7z`/folder/loose into `.launcher\staging\<tx_id>\` without touching `bin\` |
| `mods:commit_install` / `cancel_install` | `{ tx_id, resolutions?, target_overrides?, enable_loaders? }` / `{ tx_id }` | `{ installed: true, tx_id, mod, snapshot_id, enabled_loaders }` / `{ cancelled: true, tx_id }` | `commit_install` is `LOCKED` while running; snapshots overwritten files for rollback |
| `mods:toggle` / `uninstall` / `rollback_tx` | `{ mod_id, enabled, force_deps?, also_enable_loaders? }` / `{ mod_id, remove_user_data?, force_deps? }` / `{ tx_id }` | Transactional outcome + warnings/snapshot IDs | `LOCKED` while running; hard-blocks VISE Core & `<game>` bundles from uninstall |
| `mods:get_mod_config` / `save_mod_config` | `{ path?, mod_id? }` / `{ path, updates?, patch?, raw_text?, allow_live_reload? }` | Structured + raw config incl. `ultrawide_conflict_warning` / `{ path, changed, backup_id, sha256 }` | Supports 19+ configs incl. `uw-options.ini` & `HUD169.ini` |
| `mods:get_vise_integrity` | `{}` | `ViseIntegrityReport` (156 files) | Read-only SHA-256 audit of `bin\.vise-install-manifest.json` |
| `mods:set_online_updates_enabled` | `{ enabled: bool }` | `{ enabled: bool }` | Master offline gate (`LauncherPrefs.mod_online_update_checks`); `false` guarantees ZERO outbound mod HTTP requests |
| `mods:check_updates` | `{ mod_id?: string }` | `{ enabled, skipped, checked_count, updates_available, results: map }` | Returns `{ enabled: false, skipped: true, checked_count: 0, results: {} }` immediately when offline gate is OFF; uses concurrent worker pool + caches to `.launcher\mod-updates-cache.json` |
| `mods:download_update` | `{ mod_id: string, asset_url?: string }` | `{ ok, cancelled?, mod_id, downloaded_path, sha256, stage_plan? }` | Refuses with `VALIDATION` if offline gate is OFF; downloads via system-aware `core::downloader` (emits `download_progress`) and hands off into `stage_install` |
| `mods:cancel_download` | `{ download_id?: string }` | `{ cancelled: bool }` | Cancels active mod update download and cleans up `.part` file |
| `mods:set_update_source` | `{ mod_id: string, source: ModUpdateSource \| null }` | `{ mod_id, effective_source }` | Saves per-mod GitHub/Gitea/JSON/Disabled feed override in `.launcher\mods-registry.json` |
| `mods:get_usage_guide` | `{ mod_id?: string }` | Per-mod `ModUsageGuide` or general 5-section `GeneralUsageGuide` + searchable hotkey cheatsheet | Backed by 32+ curated guides + dynamic README/Luau/INI comment & hotkey extractor |
| `mods:open_release_url` | `{ url: string }` | `{ opened: true, url }` | Validates HTTPS URL before opening default browser |

---

## 9. `runners:*` — Multi-Runner Discovery, Isolation & Secure Downloader

Implemented in `src/services/runners/{mod,discovery,download,store}.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `runners:list` / `runners:scan` | `{ rescan?, include_local_appdata?, extra_dirs? }` | `{ active_runner_id, active_runner, runners[], last_scan_utc, scan_roots, game_dir }` | Read-only shallow sentinel discovery (auto-disables `%LOCALAPPDATA%` under `%TEMP%`) |
| `runners:set_active` | `{ runner_id?: string, id?: string }` | `{ active_runner_id, active_runner, resolved_spec }` | `LOCKED` while running; emits `runners_changed` |
| `runners:add_custom` / `update_custom` / `remove_custom` | Runner config fields / `{ id }` | `{ runner, active_runner_id }` / `{ removed_id, active_runner_id, active_runner }` | Rejects `<game-dir>`, `game_scarlett_master.exe`, `backups/`, `.disabled/`; cannot remove `builtin-hustler` |
| `runners:inspect` / `get_active_spec` | `{ id?, path? }` / `{ console? }` | `{ runner, spec, suggested_custom? }` / `{ runner, spec: ResolvedRunnerSpec }` | `inspect` computes on-demand SHA-256 of executable & companion DLL |
| `runners:list_catalog` | `{}` | `{ catalog: RunnerCatalogEntry[], system_profile: SystemNetProfile, threads_override, effective_threads, download_dir }` | Lists the 8 verified upstream repos (`larp-more-better`, `vodka`, `Suspect`, `tequila`, `vcrr`, `yotikz`, `clancy-larp`, `kelvaroq`) + live CPU/RAM auto-thread calculation |
| `runners:fetch_releases` | `{ catalog_id?: string, custom_url?: string }` | `{ releases[], source_label, host }` | Fetches GitHub / Gitea / Forgejo release assets via hardened `core::http_client` |
| `runners:download_runner` | `{ catalog_id?, release_tag?, asset_url, asset_name?, expected_sha256?, display_name?, set_active? }` | `{ ok, cancelled?, runner, extract_dir, sha256 }` | Multi-threaded `core::downloader` (emits `download_progress`), fail-closed SHA-256 check, safe `.zip`/`.7z` extraction into `.launcher\runners\` (1 GiB / 4,096 files / zip-slip / symlink / `assert_not_inside_game_dir()` guards), registers isolated `RunnerLocal` profile |
| `runners:cancel_download` | `{ download_id?: string }` | `{ cancelled: bool }` | Signals cancellation and removes partial files |
| `runners:set_download_threads` | `{ threads: u32 \| null }` | `{ download_threads_override, effective_threads, system_profile }` | Persists `1..=8` override or `null` (Auto) into `LauncherPrefs` |

---

## 10. `saves:*` — Binary Slot Inspector, Atomic ZIP Vault & Custom Folders

Implemented in `src/services/saves/{mod,junction}.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `saves:get_state` | `{}` | `{ game_running, active_console, backup_dir { path, default_path, is_custom, exists, free_bytes }, series_x: ConsoleSaveState, series_s: ConsoleSaveState, backups: SaveBackupRecord[], legacy_archives: SaveBackupRecord[] }` | Pure read-only binary `manifest` slot inspection (`SARC0015`, `SARC0000..`, `Player`, `SettingsProfileSettings`), junction state, and legacy archive discovery |
| `saves:create_backup` | `{ console?: "x"\|"s", label?: string }` | `{ backup: SaveBackupRecord }` | `LOCKED` while running; writes atomic ZIP with `save-backup-meta.json` (`gta6hust.save_backup.v1`) + SHA-256 |
| `saves:restore_backup` | `{ backup_id: string, target_console?: "x"\|"s" }` | `{ restored: true, console, pre_restore_backup, slot_count, file_count }` | `LOCKED` while running; creates automatic `pre_restore` backup, then atomic `saves.new → saves` swap |
| `saves:import_zip` | `{ zip_path: string, target_console?: "x"\|"s" }` | `{ imported: true, console, pre_import_backup, detected_layout, file_count, slot_count }` | `LOCKED` while running; enforces 512 MiB / 10,000-file limits; normalizes `saves/...`, `7952987A/saves/...`, or bare `<user_hex>/...` layouts |
| `saves:copy_between_consoles` | `{ from: "x"\|"s", to: "x"\|"s" }` | `{ copied: true, from, to, pre_copy_backup, file_count }` | `LOCKED` while running; creates automatic `pre_copy` backup of destination before atomic swap |
| `saves:set_backup_dir` | `{ path: string \| null }` | `{ backup_dir }` | Validates target (`assert_not_inside_game_dir()`) and persists `LauncherPrefs.save_backup_dir` |
| `saves:set_active_saves_dir` | `{ console: "x"\|"s", path: string \| null, move_existing?: bool }` | `{ console, active_path, junction_active, pre_move_backup? }` | `LOCKED` while running; creates/updates non-admin Win32 NTFS Directory Junction (`FSCTL_SET_REPARSE_POINT`) or Linux POSIX directory symlink; `null` resets via `remove_junction_only()` without deleting target files; rejects `<game-dir>` and X/S overlap |
| `saves:delete_backup` | `{ backup_id: string }` | `{ deleted: string }` | Rejects read-only legacy `backups\saves-*` / root `save-*.zip` (`VALIDATION`) |

---

## 11. `portwatch:*` — PortWatch VI Live Tracker & Diff Scheduler

Implemented in `src/services/portwatch/{mod,scheduler}.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `portwatch:get_state` | `{}` | `PortWatchStatePayload` (`enabled`, `update_interval`, `update_interval_label`, `next_check_utc`, `last_checked_utc`, `last_success_utc`, `last_error`, `cache_status`, `syncing`, `unread_count`, `unseen_pinned`, `snapshot`, `diff`, `local_runners`, `source_name`, `source_url`, `source_repo_url`) | Pure read-only load of `.launcher\portwatch-cache.json` + local runner cross-reference |
| `portwatch:refresh` | `{ force?: bool }` | `PortWatchStatePayload` | Fetches `https://portwatch-vi.xyz/data/{community,tracker,pinned}.json` with `If-None-Match` ETags (skips affiliate endpoints), computes diff, persists cache, emits `portwatch_updated` |
| `portwatch:mark_seen` *(alias `mark_changes_read`)* | `{}` | `{ unread_count: 0, unseen_pinned: false }` | Marks latest diff ID & pinned announcement seen; clears Left Rail badge |
| `portwatch:set_schedule` | `{ interval: "manual"\|"1h"\|"6h"\|"12h"\|"daily"\|"weekly" }` | `{ update_interval, update_interval_label, next_check_utc }` | Updates `LauncherPrefs.portwatch_update_interval`, wakes `Condvar` scheduler, emits `portwatch_schedule_changed` |
| `portwatch:set_enabled` | `{ enabled: bool }` | `{ enabled, update_interval, next_check_utc }` | Updates `LauncherPrefs.portwatch_enabled`, parks/wakes scheduler, emits `portwatch_schedule_changed` |
| `portwatch:open_url` *(alias `open_external`)* | `{ url: string }` | `{ opened: true, url }` | Strict HTTPS validation before launching browser |

---

## 12. `settings:*` & `accessibility:*` — Themes, Discord, Updater, Finder & WCAG Suite

Implemented in `src/services/settings/{mod,discord_rpc,finder,updater}.rs` and `src/services/accessibility.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `settings:get_state` | `{}` | `{ build_info, prefs, themes[], themes_dir, discord_status, last_update_check, game_paths, scan_preview, game_running }` | Complete Settings dashboard snapshot incl. compile-time `BUILD_GIT_SHA`, `BUILD_DATE_UTC`, `LAUNCHER_TARGET_TRIPLE` |
| `settings:list_themes` | `{}` | `{ active_theme, themes_dir, themes[] }` | Lists 5 built-in themes + `.launcher\themes\*.json` |
| `settings:apply_theme` | `{ theme_id?: string, id?: string }` | `{ active_theme, theme }` | `WritePolicy::internal_state`; updates lock-free `ACTIVE_SLOTS` immediately and emits `theme_changed` (live DWM titlebar re-skin) |
| `settings:import_theme_file` | `{ path: string, apply?: bool (default true) }` | `{ active_theme, theme, saved_path }` | Validates `gta6hust.theme.v1` JSON (`<= 128 KiB`, hex colors), copies to `.launcher\themes\`, emits `theme_changed` |
| `settings:export_theme_template` | `{ path?: string }` | `{ path }` | Exports clean Vice-Noir starter `gta6hust.theme.v1` JSON template |
| `settings:delete_custom_theme` | `{ theme_id?: string, id?: string }` | `{ deleted, active_theme }` | Blocks deleting the 5 built-ins (`VALIDATION`) |
| `settings:set_controller_nav` | `{ enabled: bool }` | `{ controller_nav_enabled }` | Toggles foreground-only XInput UI navigation |
| `settings:set_discord_rpc` / `get_discord_status` | `{ enabled: bool, client_id?: string }` / `{}` | `{ discord_rpc_enabled, discord_client_id, discord_status }` / `DiscordRpcStatus` | Starts/stops pure-native Named Pipe / Unix Socket Discord IPC worker |
| `settings:check_launcher_update` | `{ force?: bool }` | `{ current_version, latest_version, update_available, release_url, asset_url?, asset_sha256?, checked_at_utc, notes? }` | Queries GitHub Releases HTTPS API; respects `auto_update_enabled` when `force != true` |
| `settings:set_auto_update` | `{ enabled: bool }` | `{ auto_update_enabled }` | Toggles startup update check |
| `settings:apply_launcher_update` | `{ asset_url: string, expected_sha256?: string }` | `{ staged: true, updated_path, restart_required }` | `LOCKED` while running; strict GitHub HTTPS host allowlist, PE64 (`pelite`) + SHA-256 verification, atomic self-replace |
| `settings:open_release_page` | `{ url?: string }` | `{ opened: true, url }` | Opens verified GitHub release HTTPS page |
| `settings:set_game_paths` | `{ game_dir?: string, custom_executable_override?: string \| null }` | `{ game_paths }` | `LOCKED` while running for `game-dir.txt`; blocks `game_scarlett_master.exe` & `<game-dir>` for executable override |
| `settings:scan_for_game` | `{ permission_granted: true, extra_roots?: string[] }` | `{ candidates[], scanned_dirs, elapsed_ms, truncated }` | **REQUIRES `permission_granted: true`** (`VALIDATION` otherwise); read-only bounded scan (`depth <= 3`, `<= 25,000` dirs, `<= 8 s`, skips system dirs/symlinks; checks Steam/Heroic/Lutris/Bottles on Linux) |
| `settings:set_portwatch_schedule` | `{ enabled?: bool, interval?: string }` | `{ portwatch_enabled, portwatch_update_interval, next_check_utc }` | Convenience mirror of `portwatch:set_enabled` + `set_schedule` |
| `settings:set_ultrawide_layout` | `{ mode: "compact_centered" \| "full_width" }` | `{ ultrawide_layout_mode }` | Persists viewport width ergonomics mode |
| `settings:get_accessibility` *(alias `accessibility:get_accessibility`)* | `{}` | `{ accessibility: AccessibilityPrefs }` | Read-only load (normalized & clamped) |
| `settings:set_accessibility` *(alias `accessibility:set_accessibility`)* | `{ accessibility?: {...} }` or flat `{ colorblind_mode?, semantic_symbols?, ui_scale?, high_contrast?, strong_focus_rings?, reduced_motion?, relaxed_spacing? }` | `{ accessibility: AccessibilityPrefs }` | `WritePolicy::internal_state` (safe while game running); clamps `ui_scale` to `0.85..=1.60`; emits `accessibility_changed` |
| `settings:reset_accessibility` *(alias `accessibility:reset_accessibility`)* | `{}` | `{ accessibility: AccessibilityPrefs }` | Restores default `AccessibilityPrefs`; emits `accessibility_changed` |

---

## 13. `backups:*` — Snapshot & Backup Vault

Implemented in `src/core/backup.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `backups:list` | `{}` | `{ backups: BackupManifest[] }` | Combines `.launcher\{backups,snapshots,baselines}` + read-only `legacy:truekeys-before-w4` |
| `backups:create_manual` | `{ reason?: string }` | `{ backup: BackupManifest }` | Creates pinned multi-file checkpoint of up to 13 key config files |
| `backups:diff_backup` | `{ backup_id: string, rel_path?: string }` | `{ backup_id, diffs[] }` | Line-oriented unified diff (`<= 400` lines) |
| `backups:restore_backup` | `{ backup_id: string, rel_path?: string }` | `{ backup_id, restored[] }` | `LOCKED` while running; takes automatic pre-restore backup first |
| `backups:delete_backup` | `{ backup_id: string }` | `{ deleted: string }` | Rejects `read_only`, `baseline`, and `legacy` backups |

---

## 14. `logs:*` — Sanitized Log Inspector & Diagnostic Bundles

Implemented in `src/services/logs.rs`:

| Command | Parameters | Response Fields | Notes |
|---|---|---|---|
| `logs:list_sources` | `{}` | `[{ id, label, path, rel_path, kind, exists, size_bytes }]` | Discovers core logs (`play.log`, `play-before.log`, `vise.log`, `crashes.log`, `render.pack.log`, `truekeys-status.txt`) + shallow per-mod `*.log` |
| `logs:read_tail` | `{ source?, offset?, limit?, strip_ansi? }` | `{ source, path, exists, lines, total_lines, total_bytes, nul_bytes_stripped, truncated }` | Caps tail at `4 MiB`, `limit` `1..=10000`, strips embedded `\x00` NUL bytes |
| `logs:subscribe_live` / `unsubscribe_live` | `{ source? }` | `{ subscribed }` / `{ unsubscribed: true }` | 75 ms incremental tailer (`256 KiB` carry cap) emitting `log_chunk` |
| `logs:export_diag_bundle` | `{}` | `{ path, size_bytes, file_count }` | Writes `.launcher\diag-bundle-<UTC>.zip` (zero game binaries/saves) |

---

## 15. Push Events & Native Host Signals

Delivered over `EventEmitter` (`crossbeam_channel` + `egui::Context::request_repaint()`) and native `eframe` viewport hooks:

| Event / Signal | Payload Shape | Producer | Consumer Behavior |
|---|---|---|---|
| `game_state_changed` | `GameStateSnapshot` (`state`, `pid`, `console_tier`, `lock_holder`, `active_processes[]`, `playing_locked_x`, `playing_locked_s`, `last_exit_code`, `truekeys_loaded_at_boot`, `bindings_active_at_boot`) | `LockMonitor` | Updates global lock banner, toggles mutating controls, refreshes preflight & Discord RPC on exit |
| `log_chunk` | `{ source: string, lines: string[] }` | `runner.rs`, `setup.rs`, `shaders/mod.rs`, `logs.rs` | Batched every 75 ms (`<= 64 KiB`); appends to Live Console, Setup Wizard, Shader Rebuild, or Log Inspector |
| `setup_progress` | `{ stage, message, percent, line }` | `services::launcher::setup` | Updates Setup Wizard progress bar |
| `shader_progress` | `{ stage, message, percent, completed_parts, total_parts, elapsed_secs, running, ok, cancelled }` | `services::shaders` | Drives Shader Rebuild Studio progress & elapsed timer |
| `download_progress` | `{ download_id, kind: "runner"\|"mod"\|"update", label, stage, downloaded_bytes, total_bytes, speed_bps, threads, percent, done, cancelled, error? }` | `core::downloader` (75 ms `Condvar`-throttled) | Drives Download Runner modal & Mod Update progress bars |
| `monitors_changed` | Full monitor state payload (`monitors[]`, `target_game_monitor`, `live_game_monitor`, ...) | `services::monitors` | Updates Launch Hub Target Display selector & Graphics Studio Monitor Topology canvas |
| `runners_changed` | `{ active_runner_id, active_runner, resolved_spec }` | `services::runners` | Updates Launch Hub, Left Rail pill, PortWatch local matches, and Runners view |
| `portwatch_updated` | `PortWatchStatePayload` | `services::portwatch` & `scheduler.rs` | Updates PortWatch VI view & Left Rail unread badge (`nav_badges.portwatch_updates`) |
| `portwatch_schedule_changed` | `{ enabled, update_interval, update_interval_label, next_check_utc }` | `services::portwatch` / `services::settings` | Syncs cadence controls between PortWatch VI and Settings → Updates & Sync |
| `theme_changed` | `{ theme_id, theme: ThemeSummary }` | `services::settings` | Re-applies `ThemePalette` visuals and Win32 DWM caption/text titlebar colors live on the next frame |
| `accessibility_changed` | `{ accessibility: AccessibilityPrefs }` | `services::accessibility` / `services::settings` | Recomputes CVD/WCAG `ACTIVE_SLOTS`, UI zoom (`pixels_per_point`), semantic labels, focus rings, reduced motion, and relaxed spacing immediately |
| `key_captured` | `{ vk, scan_code, extended, source, mode }` | `host::key_capture::HwndKeyCapture` | Routed to `ControlsView` → `KeyCaptureModal` |
| `drag_drop` *(native viewport)* | `egui::DroppedFile` OS paths | `LauncherApp::handle_os_drag_and_drop` | Renders drop overlay, switches to `Route::Mods`, opens `ModInstallModal` staging preview |
| `close_requested` *(native viewport)* | `ctx.input(|i| i.viewport().close_requested())` | `LauncherApp::ui` | Opens `diff_confirm` if `state.has_any_dirty()`; stops `LockMonitor`, PortWatch scheduler, Discord RPC, and log tailers on clean exit |
