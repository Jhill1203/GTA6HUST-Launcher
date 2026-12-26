# Configuration & Mod Formats Reference (`v1.2.0`)

This document is the authoritative technical specification for every configuration file, environment override, mod packaging standard, save archive format, custom theme schema, and launcher state file managed by **GTA6HUST Launcher `v1.2.0`** across Windows and Linux. Every path, precedence rule, validation bound, and format detail below is verified directly against the launcher source (`src/core/*`, `src/services/*`, and `src/native_ui/theme.rs`).

---

## Table of Contents

1. [Directory Topology & Write-Protection Boundaries](#1-directory-topology--write-protection-boundaries)
2. [`settings.ini` (138-Key Graphics, Ultrawide/HUD & DualSense Layout)](#2-settingsini-138-key-graphics-ultrawidehud--dualsense-layout)
3. [Root `.txt` CRLF Files, Entitlements, Environment Parity & Traps](#3-root-txt-crlf-files-entitlements-environment-parity--traps)
4. [`bin\truekeys.ini` (25-Section AST & Synthetic `F13..F23` Plumbing)](#4-bintruekeysini-25-section-ast--synthetic-f13f23-plumbing)
5. [`bindings.ini` (Hustler Built-In KBM & Safe Mode)](#5-bindingsini-hustler-built-in-kbm--safe-mode)
6. [Mod Configuration Files (19+ Files) & 4-Dialect Key Mapping](#6-mod-configuration-files-19-files--4-dialect-key-mapping)
7. [6-Layer Mod Ecosystem, `.vmod` Spec & Quarantine Rules](#7-6-layer-mod-ecosystem-vmod-spec--quarantine-rules)
8. [Save Vault Format (`save-backup-meta.json`) & Folder Routing](#8-save-vault-format-save-backup-metajson--folder-routing)
9. [Custom Theme Schema (`.launcher\themes\*.json`)](#9-custom-theme-schema-launcherthemesjson)
10. [Portable `.launcher\` State Schemas & `LauncherPrefs`](#10-portable-launcher-state-schemas--launcherprefs)

---

## 1. Directory Topology & Write-Protection Boundaries

By default, the launcher resolves `<ROOT>` to the GTA6HUST port root (the directory containing `PLAY.cmd` or `bin\larp.exe` / `bin/larp`), or the explicit directory passed via `--root <dir>`.

- **Standard Portable Mode**: `<KEEP> = <ROOT>`.
- **`.larp-root` Mode**: If `<ROOT>\.larp-root` exists:
  - **Windows**: `<KEEP>` redirects to `%LOCALAPPDATA%\Hustler` (matching `PLAY.cmd`).
  - **Linux**: `<KEEP>` redirects to `$XDG_DATA_HOME/Hustler` (or `~/.local/share/Hustler`).
  - Moves `console.txt`, `rays.txt`, `dlss-preset.txt`, `rr-preset.txt`, `data\`, `data-series-s\`, `cache\`, and `logs\` into `<KEEP>`.

```text
<ROOT>\                                # e.g. H:\GTA6HUST\
├── GTA6HUST-Launcher.exe              # Standalone pure-native Rust binary (or GTA6HUST-Launcher on Linux)
├── PLAY.cmd                           # READ-ONLY (never modified by launcher)
├── game-dir.txt                       # CRLF path to <game-dir>
├── console.txt                        # CRLF: "x" or "s" (in <KEEP>)
├── rays.txt                           # CRLF: "y" or "n" (in <KEEP>)
├── dlss-preset.txt                    # CRLF: "a" | "j" | "k" | "l" | "m" (in <KEEP>)
├── rr-preset.txt                      # CRLF: "a" | "d" | "e" | "f" (in <KEEP>)
├── bindings.ini                       # Hustler built-in KBM (flat INI, CRLF)
├── uw-options.ini                     # Optional legacy ultrawide config (also checked at bin\uw-options.ini)
├── data\7952987A\                     # Series X profile (<KEEP>\data\7952987A\)
│   ├── settings.ini                   # 138-key graphics, ultrawide/HUD & DualSense settings (LF)
│   ├── saves\                         # Isolated Series X saves (or NTFS Junction / POSIX Symlink to custom dir)
│   ├── playing                        # Exclusive kernel DELETE_ON_CLOSE (Win) / flock (Linux) lock
│   ├── lost-with.txt                  # Last crash/device-lost reason (read-only)
│   └── crashes.log                    # Crash log (read-only)
├── data-series-s\7952987A\            # Series S profile (<KEEP>\data-series-s\7952987A\)
│   ├── settings.ini                   # Bootstrapped with 1920x1080 on first edit/launch
│   ├── saves\                         # Isolated Series S saves (or NTFS Junction / POSIX Symlink)
│   └── playing
├── cache\                             # Shared caches (<KEEP>\cache\)
│   ├── pipelines\pc\                  # PSO pipeline cache (pipelines.bin, ready-*.bin, collected*.txt)
│   └── dstorage\                      # DirectStorage unpacked texture cache (NEVER deleted by shader rebuild)
├── logs\                              # Launch logs (<KEEP>\logs\)
│   ├── play.log                       # Current/latest run stdout+stderr tee
│   └── play-before.log                # Previous run rotated copy
├── bin\
│   ├── larp.exe, hustler.exe, hustler_game.dll, shadermaker.exe
│   ├── .backup\                       # READ-ONLY backups (incl. hustler_game.stock.dll for Tier 2 UW)
│   ├── render.pack, render.pack.txt, render.pack.log, made.txt
│   ├── render.making\                 # Resumable shadermaker.exe work dir (cleared on Clean Full Rebuild)
│   ├── render.pack.bak                # Ephemeral auto-backup during Clean Full Rebuild (restored on cancel/error)
│   ├── D3D12\D3D12Core.dll            # Direct3D 12 Agility SDK 1.621.0
│   ├── dlss\                          # nvngx_dlss.dll, nvngx_dlssd.dll, optional dlssnr/latewarp
│   ├── streamline\                    # sl.interposer.dll, sl.dlss_g.dll, sl.reflex.dll, etc.
│   ├── xinput1_4.dll                  # VISE proxy (temporarily .off during Full Vanilla Bypass)
│   ├── vise_core.dll, ViceHook.dll, vise.ini, vise.log, ViceHook.ini
│   ├── vise-bundle.json               # Installed VISE version & preserved_user_files list
│   ├── .vise-install-manifest.json    # READ-ONLY 156-file VISE SHA-256 manifest
│   ├── .vise-mods-manifest.json       # .vmod registry (vise.mods-manifest.v1)
│   ├── truekeys.ini, truekeys-status.txt, truekeys-names-1.txt
│   ├── mods\                          # Layer 1: Hustler native .dll/.asi (+ .disabled/, stream/, textures/)
│   ├── plugins\                       # Layer 2: VISE/SHVI/ViceHook .asi (+ .disabled/, per-mod subdirs)
│   ├── scripts\                       # Layer 3: VISE Luau .luau (+ .disabled/, lib/, preserved .data/)
│   └── packages\                      # Layer 4: VISE folder packages (<id>/vise.mod.json + .disabled/)
├── backups\                           # READ-ONLY legacy user backups (truekeys.ini.before-w4.bak, saves-*)
├── source\                            # READ-ONLY port source tree
└── .launcher\                         # Portable launcher state on same NTFS/POSIX volume
    ├── launcher-prefs.json            # Master LauncherPrefs (gta6hust.launcher_prefs.v1)
    ├── runners.json                   # Active runner, custom runners & overrides
    ├── mods-registry.json             # Reconciled mods, custom update sources & tx log
    ├── mod-updates-cache.json         # Cached online mod update check results
    ├── portwatch-cache.json           # Cached PortWatch VI snapshot, ETags & diff history
    ├── crash-recovery.json            # Ephemeral; exists ONLY during Full Vanilla Bypass
    ├── safe-bindings.ini              # Zero-mutation Safe Mode KBM config
    ├── save-backups\                  # Default Save Vault ZIP backups (gta6hust.save_backup.v1)
    ├── themes\                        # User-imported custom JSON themes (gta6hust.theme.v1)
    ├── runners\                       # Downloaded isolated PC runners (RunnerLocal)
    ├── downloads\                     # Temporary .part & staged update/runner downloads
    ├── updates\                       # Verified launcher self-update staging dir
    ├── wineprefix\                    # Managed Proton/Wine prefix on Linux (when running .exe runners)
    ├── baselines\                     # Immutable first-edit backups
    ├── backups\                       # Auto (max 50 pruned) & manual timestamped bundles
    ├── snapshots\                     # Transactional mod install/uninstall rollback bundles
    ├── staging\                       # Ephemeral mod staging before commit
    └── disabled-staging\              # Quarantine for recursive-scan mods (mods/stream/, mods/textures/)
```

### Hard Zero-Touch Protected Paths

Enforced inside `LauncherPaths::assert_writable_launcher_target()` and `LauncherPaths::assert_not_inside_game_dir()` before every single file write, rename, junction creation, or delete:

| Protected Path | Policy | Error Code |
|---|---|---|
| `<game-dir>\**` (from `game-dir.txt`) | Strictly **read-only** (only read for `game_scarlett_master.exe` / `shaders.rpf` validation and cover art `xbs_splash.png`, `xbs_logo_480.png`, `xbs_logo_150.png`) | `EXTERNAL_GAME_FILES` |
| `<ROOT>\PLAY.cmd` | Never modified | `VALIDATION` |
| `<ROOT>\source\**` | Never modified | `VALIDATION` |
| `<ROOT>\backups\**` | Read-only legacy vault (`truekeys.ini.before-w4.bak`, `saves-*`, root `save-*.zip` can be diffed/restored, never deleted) | `VALIDATION` |
| `<ROOT>\bin\.backup\**` & `<ROOT>\bin\plugins\.backup\**` | Never modified (preserves stock backups such as `bin\.backup\hustler_game.stock.dll`) | `VALIDATION` |
| `<ROOT>\bin\.vise-install-manifest.json` | Read-only VISE Core Integrity Doctor baseline | `VALIDATION` |
| `<ROOT>\bin\profiles\**` | Never modified | `VALIDATION` |

---

## 2. `settings.ini` (138-Key Graphics, Ultrawide/HUD & DualSense Layout)

Located per console profile at:
- Series X: `<KEEP>\data\7952987A\settings.ini`
- Series S: `<KEEP>\data-series-s\7952987A\settings.ini`

### Exact Key Breakdown (`138` Total Keys in `v1.2.0`)

Verified directly against `src/services/graphics/schema.rs`:

| Section / Category | Key Count | Details |
|---|---:|---|
| `[picture]` — Display, Ultrawide, HUD/Safezone/FOV & HDR | 15 | `resolution` (incl. arbitrary `WxH` validated by `larp_ultrawide::covers()`), `display_mode`, `output_size`, `live_vsync`, `hdr`, `hdr_max_nits`, `hdr_paper_white`, `hdr_shadows`, `hdr_highlights`, `frame_rate`, **`hud_scale`**, **`safezone_min_x`**, **`safezone_min_y`**, **`fov_scale`**, **`loading_art`** |
| `[picture]` — Upscaling, DLSS, RR, NR, FG & Latency | 11 active + 1 `idle` | `upscaler`, `upscaler_mode`, `upscaler_sharpening`, `upscaler_sharpener`, `ray_reconstruction`, `neural_rendering`, `neural_rendering_scale`, `frame_generation`, `stay_under_screen`, `reflex`, `frame_warp` (+ idle: `frame_generator`) |
| `[picture]` — Textures & Shadows | 4 | `sharper_textures`, `texture_detail`, `sun_shadow_sharpness`, `shadow_soft_shadows` |
| `[picture]` — Camera, Post-FX, World & Overlay | 21 active + 2 `idle` | `depth_of_field`, `first_person`, `first_person_fov` (`60..=120`), `vignette`, `aim_vignette`, `dark_edges`, `heat_haze`, `darkening_strength`, `screen_overlay`, `lens_flare`, `color_temperature`, `draw_scale`, `crowd_density`, `traffic_density`, `taa`, `motion_blur`, `motion_blur_limit`, `motion_blur_scale`, `gamma` (`0..=30`), `panel_scale`, `panel_side` (+ idle: `scaling_mode`, `sync_interval`) |
| `[picture]` — DualSense Controller | 4 | `ds_speed_limiter`, `ds_haptics_gain`, `ds_speaker`, `ds_police_radio` (edited in Controls Lab; preserved untouched when Graphics Studio resets defaults unless `include_dualsense = true`) |
| `[untested]` — Engine Quality & RT (10 Thematic Sections) | 80 | Ray Tracing & Reflections (8), Lighting & Atmospherics (8), Shadows & Occlusion (9), Water & Reflections (8), Characters/Hair/Fur (6), Vehicles/Weapons/Props (6), Foliage/Terrain/Geometry (7), Textures & Streaming (5), LOD & Texture Distance Scales (15 = 2 World/Grass + 13 Mip/SLOD), GPU Pipeline & Legacy Diagnostics (8 = 4 D3D12 + 4 recessed `no_reader` keys: `desired_fps`, `graphics_quality_preset`, `texture_quality`, `sharpen_intensity`) |
| **Total** | **138** | **`58` `[picture]` + `80` `[untested]`** (`131` active Graphics Studio + `4` DualSense + `3` preserved `idle`) |

### Native Hustler Tier 2 Ultrawide & HUD Keys (`v1.2.0`)

The 5 new `[picture]` keys are honored natively by the rebuilt Hustler runtime (`bin\hustler_game.dll`, with the unmodified stock binary preserved at `bin\.backup\hustler_game.stock.dll`):

| `settings.ini` Key | Equivalent Env Var | Allowed Range / Values | Runtime Behavior |
|---|---|---|---|
| `hud_scale` | `LARP_HUD_SCALE` | `default` or `0.80`..`2.00` | Scales native GTA VI UI/HUD plane (`ui_plane_scaled()`) with `engine::budget::fit_scaled()` UI backbuffer budget expansion for values `< 1.0`. |
| `safezone_min_x` | `LARP_SAFEZONE_MIN_X` | `default` or `0.10`..`0.93` | Lowers the horizontal Display Safe Zone slider floor from stock `0.93` down to `0.10` via byte-checked `.text` page-tail cave (`SAFEZONE_CAVE = 0x5F40D00`). Presets: `0.93` (Edge-Anchored), `0.75` (21:9 Centered), `0.50` (32:9 16:9-Centered). |
| `safezone_min_y` | `LARP_SAFEZONE_MIN_Y` | `default` or `0.10`..`0.93` | Lowers the vertical Display Safe Zone slider floor from stock `0.93` down to `0.10`. |
| `fov_scale` | `LARP_FOV_SCALE` | `default` or `0.50`..`2.00` | Multiplies gameplay camera field of view cleanly across ultrawide and standard aspect ratios. |
| `loading_art` | `LARP_LOADING_ART` | `default`, `fit`, `fill` | Controls whether loading artwork letterboxes/pillarboxes (`fit`) or fills ultrawide screens edge-to-edge (`fill`). |

### Flat-Precedence Rule (`FlatWithSectionHints`) & `shadow_soft_shadows`

Hustler parses `settings.ini` **flat across the entire file with last-occurrence-wins (`rposition`) semantics**, ignoring INI section headers when looking up a key. To prevent legacy `[untested]` entries (such as `shadow_soft_shadows = ultra`) from shadowing newer `[picture]` entries, `IniPatchMode::FlatWithSectionHints` updates the **last matching line anywhere in the file in-place**, inserting under the hinted section only when absent file-wide, while auto-normalizing `shadow_soft_shadows` (`low` → `0%`, `medium` → `35%`, `high`/`ultra` → `100%`; 21 steps `0%..100%`).

### Series S Bootstrap Template

Whenever the **Series S** profile is edited or launched before `data-series-s\7952987A\settings.ini` exists, the launcher seeds the exact `PLAY.cmd:157-161` bootstrap file (LF):

```ini
; The settings with the Series S. F10 in the game changes them.
[picture]
resolution = 1920x1080
```

### `ApplyWhen` In-Game F10 Timing Semantics

| Value | Meaning in In-Game F10 Overlay | Launcher Behavior |
|---|---|---|
| `now` | Applies live immediately in F10 | Saved cleanly when game is closed (`423 LOCKED` while running) |
| `reset` | Triggers engine renderer resource rebuild in F10 | Saved cleanly when game is closed |
| `start` | Read once at startup (`resolution`, `hdr`, `aim_vignette`, `reflection_quality`) | Saved cleanly when game is closed |
| `start_to_enable` | Must be `on` at startup to arm hooks (`ray_reconstruction`), stays unlocked in F10 to toggle `off` live | Syncs `rays.txt` from active console; launcher omits `LARP_RR` by default |

---

## 3. Root `.txt` CRLF Files, Entitlements, Environment Parity & Traps

All single-value port control files are written with **strict Windows CRLF (`\r\n`)** line endings via `ini_patch::format_root_txt()` for 100% compatibility with `PLAY.cmd`:

| File | Location | Valid Values | Purpose |
|---|---|---|---|
| `game-dir.txt` | `<ROOT>` | Absolute path (no trailing `\`, no quotes) | Points to read-only GTA VI game copy containing `game_scarlett_master.exe` and `shaders.rpf` |
| `console.txt` | `<KEEP>` | `x` or `s` | Active Xbox profile (`data\` vs `data-series-s\`) |
| `rays.txt` | `<KEEP>` | `y` or `n` | Mirror of the active console's `ray_reconstruction` setting (`on` → `y`, `off`/`default` → `n`) |
| `dlss-preset.txt` | `<KEEP>` | `a`, `j`, `k`, `l`, `m` | DLSS Super Resolution model preset (`a` = Auto) |
| `rr-preset.txt` | `<KEEP>` | `a`, `d`, `e`, `f` | DLSS Ray Reconstruction model preset (`a` = Auto) |
| `bin\made.txt` | `<ROOT>\bin` | Integer release number (e.g. `6`) | Compared against `set "RELEASE=<N>"` dynamically parsed from `PLAY.cmd` |

### Ultimate Edition Entitlements (`LARP_OWNED`)
Controlled by `LauncherPrefs.entitlements` (`EntitlementPrefs`):
- `ultimate_edition_enabled` (default `true`): Master toggle.
- `pack_9pn4llbr8rch` (`9PN4LLBR8RCH`, default `true`) and `pack_9plvssh8849x` (`9PLVSSH8849X`, default `true`): Matches `PLAY.cmd:213` verbatim (`LARP_OWNED=9PN4LLBR8RCH,9PLVSSH8849X`).
- `extra_owned_ids`: Optional additional alphanumeric/hyphen/underscore store entitlement IDs appended comma-separated.
- When `ultimate_edition_enabled == false` (and `extra_owned_ids` is empty), **`LARP_OWNED` is omitted** from the launch environment (Standard Edition). An explicit `env_overrides["LARP_OWNED"]` overrides computed flags if set by a power user.

### Critical Trap #1: Never Pass `LARP_DLSS_PRESET=a` or `LARP_DLSS_RR_PRESET=a`
In `dlss-preset.txt` and `rr-preset.txt`, `a` means **Auto**, whereas passing `LARP_DLSS_PRESET=a` / `LARP_DLSS_RR_PRESET=a` in the process environment forces Hustler (`dlss.rs:119`) into legacy **Preset A (`1`)**. `build_launch_env()` omits the variable whenever the file or an override evaluates to `a`.

### Critical Trap #2: `LARP_RR` Environment Locking vs F10
By default (`prefs.lock_larp_rr_env = false`), the launcher **omits `LARP_RR`** so `settings.ini` controls initial startup while Hustler's F10 overlay remains unlocked to toggle Ray Reconstruction live. `rays.txt` is synced **strictly from the active console's `settings.ini`**.

### `%TEMP%` NGX Crash Markers
- `%TEMP%\hustler_dlssnr_ngxf18.marker` — Auto-disables DLSS 5 Neural Rendering until cleared.
- `%TEMP%\hustler_framewarp_ngxf15.marker` — Auto-disables Reflex 2 Frame Warp until cleared.
`launch:clear_crash_marker` enforces a strict 2-file allowlist (on Linux, checks `$TMPDIR` / `/tmp` and `.launcher/wineprefix` temp).

---

## 4. `bin\truekeys.ini` (25-Section AST & Synthetic `F13..F23` Plumbing)

`src/services/controls/truekeys.rs` implements a **lossless span-based AST (`TrueKeysDoc`)** preserving UTF-8 BOM, CRLF/LF endings, blank lines, inline `#` comments, exact `=` spacing, additive duplicate keys in `[native]`, and `# >>> generated` blocks byte-for-byte.

### All 25 Sections & Inheritance Hierarchy

| Category | Sections |
|---|---|
| Configuration & Macros | `[options]`, `[mouse]`, `[groups]` |
| Native Action Table | `[native]` (additive duplicate keys!) |
| Global Fallback | `[common]` |
| On-Foot & Combat Layers | `[foot]`, `[aim : -]`, `[melee : -]`, `[wheel : -]` |
| Minigame Layers | `[pool_ball : -]`, `[pool_cue : -]` |
| Vehicle Base & Layers | `[vehicle]`, `[radio : -]`, `[radio_episodes : -]`, `[talk : -]`, `[radio_tabs : -]` |
| Vehicle Subtypes | `[car : vehicle]`, `[motorbike : vehicle]`, `[bicycle : vehicle]`, `[boat : vehicle]`, `[heli : vehicle]`, `[plane : vehicle]`, `[passenger : vehicle]` |
| UI & Map Layers | `[menu : -]`, `[map : -]` |

### Binding Token Grammar
- `ACTION` / `ACTION*v` — Game `INPUT_` action (optional scale/pressure multiplier such as `VEH_ACCELERATE*level`).
- `@GROUP` — Expands macro from `[groups]`.
- `tap:X`, `tap(a-b):X`, `short:X`, `short(a-b):X`, `hold:X` — Press/release timing modifiers.
- `key:K` — Aliases physical key to a `[native]` entry `K` (frequently synthetic `F13..F23`).
- `weapon:N` / `weapon:next` / `weapon:prev` — Weapon slot cycling.
- `pad:X` — Synthesizes one of 24 pad inputs (`A..RS_RIGHT`).
- `layer:<name>` / `toggle:layer:<name>` — Activates/toggles a TrueKeys overlay layer.
- `Key =` — Suppresses parent section fallback.

### Additive Duplicates, `# >>> generated` Guard & Synthetic `F13..F23` Plumbing
- **`[native]` Additive Duplicates**: Multiple lines with the same physical key accumulate; new Expert Mode entries insert **above `# >>> generated`** unless `force_generated: true` is confirmed.
- **77 Atomic Simple-Mode Descriptors**: Rebinding paired physical keys atomically updates all linked sections while preserving internal `F13` (Weapon Wheel), `F14` (Focus/Special Ability), `F16` (Switch Shoulder), `F17`/`F18` (Scope Zoom), `F19` (ADS), `F20` (Camera View), `F21`/`F22` (Interact/Pickup/Loot/Carry), and `F23` (Reload/Melee) plumbing. Diverged custom edits are flagged `custom_fallback: true` (`409 Conflict` in Simple Mode → use Expert Mode).
- Auxiliary files: `bin\truekeys-status.txt` (parse health) and `bin\truekeys-names-1.txt` (lazy-loaded via `controls:get_action_names` for Expert Mode autocomplete).

---

## 5. `bindings.ini` (Hustler Built-In KBM & Safe Mode)

Located at `<ROOT>\bindings.ini` (flat INI, CRLF, patched via `IniPatchMode::Flat`):
- **15 Options** (with 4 restart-only keys strictly `423 LOCKED` while running: `Enabled`, `NativeAim`, `MenuMouse`, `Prompts`).
- **40 Control Slots** across Movement, Gamepad/Combat, Vehicle, Aircraft, Native Actions, and Minigame.
- **Reserved Keys**: `F5`–`F10` (`VK 0x74..0x79`) hard-blocked (`hustler-input/src/keys.rs:32`).
- **3-Way KBM Arbitration**: `truekeys.dll` active ⇒ `bindings.ini Enabled = 0`; Hustler Built-In active ⇒ `truekeys.dll` in `.disabled/` & `Enabled = 1`; `vise-mnk.asi` remains in **Standby** unless `vise-mnk.ini` explicitly sets `enabled = 1`.
- **Zero-Mutation Safe Mode KBM**: Writes `.launcher\safe-bindings.ini` (`Enabled = 1`, `NativeAim = 1`, `MenuMouse = 1`) and injects `LARP_MNK_BINDINGS=<ROOT>\.launcher\safe-bindings.ini` without touching `<ROOT>\bindings.ini`.

---

## 6. Mod Configuration Files (19+ Files) & 4-Dialect Key Mapping

### 4-Dialect Key Formatting Table (`src/services/controls/vk_map.rs`)

| Physical Key | Win32 VK (Hex) | `truekeys_name` (`truekeys.ini`) | `hustler_name` (`bindings.ini`) | `kerosene_name` (`Kerosene\settings.ini`) | `vk_decimal` (`ViceHook.ini` / `DrivingOverhaul.ini`) |
|---|---|---|---|---|---|
| Scroll Lock | `0x91` | `ScrollLock` | `0x91` | `Scroll Lock` | `145` |
| Page Up / Down | `0x21` / `0x22` | `PageUp` / `PageDown` | `PageUp` / `PageDown` | `Page Up` / `Page Down` | `33` / `34` |
| Numpad 9 / `*` | `0x69` / `0x6A` | `Num9` / `NumMultiply` | `Num9` / `0x6A` | `Num 9` / `Num *` | `105` / `106` |
| Left Shift | `0xA0` | `LShift` | `LShift` | *(not standalone)* | `160` |
| Mouse 4 (Back) | `0x05` | `Mouse4` | `Mouse4` | *(not standalone)* | `5` |
| Wheel Up | `0x0E` *(pseudo)* | `WheelUp` | `WheelUp` | *(rejected)* | *(rejected)* |
| `F13`–`F23` | `0x7C..0x86` | `F13`..`F23` *(synthetic)* | *(rejected)* | *(rejected)* | *(rejected)* |

### Registered Editable Mod Configurations (19+ Files)

| File (Root-Relative) | Format & Patch Mode | Default EOL | Live Reload? | Validation & Special Rules |
|---|---|---|---|---|
| `bin/vise.ini` | INI (`SectionScoped`) | LF | No | Enforces strict bounds (`tick_hz` `1..240`, `poll_interval_ms` `5..1000`, `max_scripts` `1..256`, `frame_gen_compat` ∈ `{auto, safe, off}`, etc.). Cross-checks DLSS Frame Gen. |
| `bin/ViceHook.ini` | INI (`SectionScoped`, `[keys]`) | CRLF | No | `reload_key` (default `145`) & `console_key` **MUST** be decimal Win32 VKs `0..255` (`GetPrivateProfileIntW`). |
| `bin/plugins/DrivingOverhaul.ini` | INI (`Flat`) | CRLF | No | 4 decimal VKs (`36`, `35`, `113`, `116`) + 5 pad button indices (`0..10`). |
| `bin/plugins/Kerosene/settings.ini` | INI (`Flat`) | LF | **Game-Closed Only** | 14 hotkeys, 15 two-button pad combos (warns on `RB+Right` ViceMenu collision), `pad_combo_window` (`30..1500` ms), `keybind.<N>` macros. |
| `bin/plugins/WardrobeStudio.ini` | INI (`SectionScoped`, `[Shop]`) | CRLF | No | `mouse_zoom`, `turn_keys_block`, `turn_keys_guard`, `truekeys_arrows` (`0..2`). |
| `bin/scripts/nofilter.luau` | Luau (`patch_luau_settings_table`) | LF | Yes (`enable_luau_watch=true`) | Surgically patches `local SETTINGS = { ... }` fields & `compare_key` preserving all surrounding Luau code and `--` comments. |
| `bin/uw-options.ini` & `uw-options.ini` *(new in `v1.2.0`)* | INI (`SectionScoped` / `Flat`) | CRLF | No | Typed ultrawide mod config editor; warns automatically via `detect_hustler_ultrawide_conflicts()` when legacy `bin/dxgi.dll` or `bin/mods/{dxgi,HUD169,ViceWide}.dll` conflict with Hustler native ultrawide. |
| `bin/mods/HUD169.ini` *(new in `v1.2.0`)* | INI (`SectionScoped` / `Flat`) | CRLF | No | Typed 16:9 HUD centering mod config with Hustler native ultrawide conflict warning. |
| `bin/mods/mandy-voice.ini` | INI (`SectionScoped`) | CRLF | Partial | Hot-reloadable EXCEPT restart-only keys `hook_files`, `kernel_hook`, `probe` (`423 LOCKED` while running). |
| `bin/mods/Motels.ini`, `rvcamp.ini`, `bin/plugins/GunEcho.ini`, `karma.ini`, `protagonist-swap.ini`, `AutoIndicators/AutoIndicators.ini`, `ImmersiveLights/ImmersiveLights.ini` | INI (`SectionScoped` / `Flat`) | CRLF | Yes | Opt-in live reload supported. |
| `bin/plugins/IncreasedStashBag.ini`, `NativeQuit.ini`, `trunk_outfits.txt` | INI / KV | CRLF | No | Restart-only (`trunk_outfits`: `5..200`, `trunk_accessories`: `3..30`). |

---

## 7. 6-Layer Mod Ecosystem, `.vmod` Spec & Quarantine Rules

### The 6 Discovery Layers
1. **Hustler Native Mods**: `bin\mods\*.dll`, `*.asi` (skipped under `LARP_NO_MODS=1`).
2. **VISE Core & Bundled Plugins**: `bin\.vise-install-manifest.json`, `bin\vise-bundle.json`, `xinput1_4.dll`, `vise_core.dll`, `ViceHook.dll`, `bin\plugins\vise-*.asi`.
3. **VISE / SHVI / ViceHook Plugins**: `bin\plugins\*.asi` and companion subdirs/configs.
4. **VISE Luau Scripts**: `bin\scripts\*.luau`, shared `bin\scripts\lib\`, preserved `bin\scripts\.data\`.
5. **VISE Folder Packages & `.vmod` Archives**: `bin\packages\<id>\vise.mod.json` and `bin\.vise-mods-manifest.json`.
6. **Streaming & Texture Overlays + External Manifests**: `bin\mods\stream\`, `bin\mods\textures\*.dgtex`, and external `<game>` manifests (`bin\mods\WardrobeStudio-setup-state.json`).

### Pure-Rust PE64/PE32 Classification (`pelite`)
- Exports `vise_plugin_init` → `vise_plugin` (`bin\plugins\`).
- Exports `shvi_plugin_load` → `shvi_compat` (`bin\plugins\`).
- Imports `ViceHook.dll` → `vice_hook_compat` (`bin\plugins\`).
- Generic `.dll` → `native_dll` (`bin\mods\`); generic `.asi` → prompts user (`bin\plugins\` vs `bin\mods\`).
- `RSC8` magic (`0x38435352`) / `.zft`/`.zdr`/`.ztd`/`.zcd`/`.zdd`/`.zbn`/`.zmap`/`.ztyp`/`.zmt`/`.zpt`/`.znd` → `bin\mods\stream\`; `.dgtex` → `bin\mods\textures\`.
- Core runtime binaries (`xinput1_4.dll`, `vise_core.dll`, `ViceHook.dll`, `hustler_game.dll`, `hustler.exe`, `larp.exe`, `shadermaker.exe`, `D3D12Core.dll`, `nvngx_*.dll`, `sl.interposer.dll`, etc.) are **hard-blocked** from mod installer overwrite.

### `.vmod` Package Format (`vise.vmod.v1`) & `.vise-mods-manifest.json`
- ZIP archive with UTF-8 (no BOM) `vmod.json`; limits: `512` files, `1 MiB` manifest, `128 MiB` per entry, `256 MiB` total uncompressed, `250` bytes max relative path; rejects Zip-Slip, symlinks, encrypted entries, reserved Windows device names, hidden/`.` segments, and case collisions.
- Allowed prefixes: `scripts/...`, `plugins/<file>`, `plugins/locales/...`, `mods/stream/...`. Every payload SHA-256 must match `vmod.json` verbatim.
- `bin\.vise-mods-manifest.json` (`vise.mods-manifest.v1`) preserves `.vmod` records on disable and deletes cleanly when empty after uninstall.

### Non-Destructive Toggle Modes & External `<game>` Protection
- **`dot_disabled`**: Top-level `bin\mods\*`, `bin\plugins\*`, `bin\scripts\*`, `bin\packages\<id>\` move to `bin\<layer>\.disabled\`.
- **`quarantine`**: Recursive `bin\mods\stream\**` and `bin\mods\textures\**` move to `.launcher\disabled-staging\<mod_id>\<bin_rel>` (because `vise-vfs` and `vise-textures` scan recursively).
- **`stay`**: Configs, `scripts\.data\`, and `<game>` files stay untouched.
- **External `<game>` Manifests** (e.g., *Wardrobe Studio*): Toggle disables only `bin\` entry points; uninstall is hard-blocked (`EXTERNAL_GAME_FILES`) pointing to `ws-setup`.

### Per-Mod Update Sources (`ModUpdateSource`)
Stored per mod inside `.launcher\mods-registry.json` (and cached in `.launcher\mod-updates-cache.json`):
- `GithubRelease { owner, repo, asset_pattern? }`
- `GiteaRelease { base_url, owner, repo, asset_pattern? }` (used e.g. for Forgejo / Codeberg / `git.gtahub.st`)
- `JsonManifest { url }`
- `Disabled`

---

## 8. Save Vault Format (`save-backup-meta.json`) & Folder Routing

Implemented in `src/services/saves/{mod,junction}.rs`:

### Save Vault ZIP Format (`gta6hust.save_backup.v1`)
Stored by default in `.launcher\save-backups\save-<console>-<kind>-<UTC>.zip` (or custom `LauncherPrefs.save_backup_dir`):
- Embedded `save-backup-meta.json`:
  ```json
  {
    "schema": "gta6hust.save_backup.v1",
    "id": "save-x-manual-20261226T180000Z-1",
    "console": "x",
    "label": "Pre-Heist Checkpoint",
    "kind": "manual",
    "created_at_utc": "2026-12-26T18:00:00Z",
    "source_path": "H:\\GTA6HUST\\data\\7952987A\\saves",
    "slot_count": 4,
    "story_slot_count": 1,
    "file_count": 18,
    "total_uncompressed_bytes": 12451840,
    "content_sha256": "<64-char-hex>",
    "slots": [
      {
        "name": "SARC0015",
        "shown_name": "Autosave",
        "kind": "autosave",
        "display_label": "Autosave (SARC0015)",
        "latest_version": 12,
        "version_count": 2,
        "part_count": 3,
        "latest_bytes": 4194304,
        "total_bytes": 8388608,
        "last_modified_utc": "2026-12-26T17:58:10Z",
        "healthy": true
      }
    ]
  }
  ```
- **Kinds**: `"manual"`, `"pre_restore"`, `"pre_import"`, `"pre_copy"`, `"pre_move"`.
- **Import Security Limits**: Max `512 MiB` uncompressed, max `10,000` files, Zip-Slip & symlink rejection; accepts `saves/...`, `7952987A/saves/...`, or bare `<user_hex>/...` archive layouts.
- **Binary Manifest Parser**: Reads Hustler's binary save `manifest` to classify `SARC0015` (`autosave`), `SARC0000..` (`story`), `Player` (`player`), and `SettingsProfileSettings` (`profile`).

### Custom Active Saves Folder Routing (`junction.rs`)
- **Windows**: Non-admin NTFS Directory Junction created via Win32 `DeviceIoControl` (`FSCTL_SET_REPARSE_POINT`, `IO_REPARSE_TAG_MOUNT_POINT`) and inspected via `FSCTL_GET_REPARSE_POINT`. Resetting uses `remove_junction_only()` (removes strictly the reparse point, never deleting files in the target folder).
- **Linux**: Standard POSIX directory symlink (`std::os::unix::fs::symlink`) with `unlink` reset.
- **Guardrails**: Blocks `<game-dir>` (`EXTERNAL_GAME_FILES`), blocks overlapping Series X and Series S targets, blocks pointing inside `data\7952987A\saves` recursively, and creates an automatic `pre_move` backup before moving files.

---

## 9. Custom Theme Schema (`.launcher\themes\*.json`)

Implemented in `src/native_ui/theme.rs` (`THEME_SCHEMA_V1 = "gta6hust.theme.v1"`, max file size `128 KiB`):

```json
{
  "schema": "gta6hust.theme.v1",
  "id": "neon-miami",
  "name": "Neon Miami Custom",
  "author": "YourName",
  "description": "Custom twilight cyan & magenta palette.",
  "dark_mode": true,
  "colors": {
    "bg_canvas": "#0D0816",
    "bg_rail": "#130D21",
    "bg_surface_1": "#1A122B",
    "bg_surface_2": "#24193B",
    "bg_surface_3": "#2F214C",
    "bg_input": "#140D23",
    "border_subtle": "#2E2145",
    "border_strong": "#463466",
    "border_pink_glow": "#B83B7A",
    "text_primary": "#F8F2FF",
    "text_secondary": "#BCAED1",
    "text_muted": "#82729B",
    "accent_pink": "#F24998",
    "accent_coral": "#FF6B5B",
    "accent_gold": "#FFAD42",
    "accent_violet": "#6C5CE7",
    "accent_teal": "#22D3C5",
    "accent_mint": "#3DDC97",
    "accent_crimson": "#FF4D6D",
    "cta_left": "#F24998",
    "cta_mid": "#FF6B5B",
    "cta_right": "#FFAD42",
    "titlebar_bg": "#130D21",
    "titlebar_text": "#F8F2FF"
  }
}
```

- Any omitted key in `colors` inherits gracefully from **Vice-Noir** defaults.
- All colors are validated as strict `#RRGGBB` (or `#RRGGBBAA`) hex values; `id` is sanitized to lowercase `[a-z0-9-_]` and cannot collide with the 5 immutable built-in theme IDs (`vice-noir`, `leonida-sunset`, `vice-ocean`, `midnight-obsidian`, `high-contrast-tactical`).
- Active colors are stored in lock-free `ACTIVE_SLOTS: [AtomicU32; 24]` so Accessibility CVD/WCAG transforms run at zero contention on top of `BASE_PALETTE` and live-update the Win32 DWM titlebar (`titlebar_bg` / `titlebar_text`).

---

## 10. Portable `.launcher\` State Schemas & `LauncherPrefs`

All launcher-owned metadata lives inside `<ROOT>\.launcher\` on the same filesystem volume (enabling atomic `MoveFileExW` / POSIX `rename`) and is created lazily only when a write occurs:

| File / Directory | Schema Identifier | Purpose |
|---|---|---|
| `.launcher\launcher-prefs.json` | `gta6hust.launcher_prefs.v1` | Complete `LauncherPrefs` (see fields below) |
| `.launcher\runners.json` | `gta6hust.runners.v1` | `active_runner_id` (`builtin-hustler`), `custom_runners[]`, `runner_overrides{}` |
| `.launcher\mods-registry.json` | `gta6hust.mods_registry.v1` | Reconciled `mods[]`, per-mod `update_source`, `owned_files[]`, `transactions[]` |
| `.launcher\mod-updates-cache.json` | `gta6hust.mod_updates_cache.v1` | Cached upstream release checks & download URLs (never fetched when `mod_online_update_checks == false`) |
| `.launcher\portwatch-cache.json` | `gta6hust.portwatch_cache.v1` | Cached `PortWatchSnapshot`, `etags { community, tracker, pinned }`, 100-entry `diff` history, `last_seen_change_id` |
| `.launcher\crash-recovery.json` | *(ephemeral JSON)* | Written BEFORE swapping `bin\xinput1_4.dll` → `.off` in Full Vanilla Bypass; reconciled automatically on next startup |
| `.launcher\safe-bindings.ini` | Flat INI (CRLF) | Zero-mutation Safe Mode KBM config loaded via `LARP_MNK_BINDINGS` |
| `.launcher\save-backups\` | `gta6hust.save_backup.v1` | Timestamped Save Vault ZIP archives |
| `.launcher\themes\*.json` | `gta6hust.theme.v1` | Imported user custom color themes |
| `.launcher\runners\` | *(isolated dirs)* | Downloaded PC runners registered as `RunnerLocal` + `MinimalPlusOverrides` |
| `.launcher\downloads\` & `updates\` | *(staging)* | Streaming `.part` downloads and verified launcher self-update payloads |
| `.launcher\baselines\`, `backups\`, `snapshots\`, `staging\`, `disabled-staging\` | `BackupManifest` / `rollback.json` | Immutable baselines, rolling 50 auto-backups, manual checkpoints, mod rollback snapshots, and recursive-mod quarantine |
| `.launcher\diag-bundle-<ts>.zip` | Deflated ZIP | Diagnostic export (`preflight.json`, NUL-sanitized logs, key configs; zero game binaries/saves) |

### Complete `LauncherPrefs` Field Reference (`src/core/prefs.rs`)

| Field | Type / Default | Purpose |
|---|---|---|
| `schema` | `"gta6hust.launcher_prefs.v1"` | Schema tag |
| `env_overrides` | `BTreeMap<String, String>` (`{}`) | Power-user `LARP_*` environment overrides |
| `lock_larp_rr_env` | `bool` (`false`) | When `false`, omits `LARP_RR` so F10 stays unlocked |
| `entitlements` | `EntitlementPrefs` (Ultimate ON) | `ultimate_edition_enabled`, `pack_9pn4llbr8rch`, `pack_9plvssh8849x`, `extra_owned_ids` → `LARP_OWNED` |
| `graphics_presets` | `Vec<SavedGraphicsPreset>` (`[]`) | User-saved graphics presets (alongside 4 built-in console presets) |
| `target_game_monitor` | `Option<String>` (`null`) | Stable Win32 device name (e.g. `\\.\DISPLAY2`) or `null` for Primary/Auto |
| `mod_online_update_checks` | `bool` (`true`) | Hard offline gate for mod update HTTP checks & downloads |
| `download_threads_override` | `Option<u32>` (`null`) | Optional `1..=8` override (`null` = automatic CPU+RAM sizing) |
| `save_backup_dir` | `Option<String>` (`null`) | Custom Save Vault directory (`null` = `.launcher\save-backups`) |
| `custom_saves_dir_x` / `custom_saves_dir_s` | `Option<String>` (`null`) | Custom Series X / S active saves directories routed via NTFS Junction / POSIX Symlink |
| `active_theme` | `String` (`"vice-noir"`) | Active built-in or custom theme ID |
| `controller_nav_enabled` | `bool` (`false`) | Foreground-only XInput UI navigation |
| `discord_rpc_enabled` / `discord_client_id` | `bool` (`false`) / `String` (`""`) | Pure native Discord Rich Presence IPC |
| `auto_update_enabled` | `bool` (`false`) | Startup GitHub Releases launcher update check |
| `custom_executable_override` | `Option<String>` (`null`) | Optional validated PC runner executable override |
| `portwatch_enabled` / `portwatch_update_interval` | `bool` (`true`) / `"daily"` | PortWatch VI live feed toggle & cadence (`manual\|1h\|6h\|12h\|daily\|weekly`) |
| `ultrawide_layout_mode` | `"compact_centered"` \| `"full_width"` | Launcher viewport max-width ergonomics (`1600px` centered vs full-width 2/3/4-col grids) |
| `accessibility` | `AccessibilityPrefs` | `colorblind_mode`, `semantic_symbols`, `ui_scale` (`0.85..=1.60`), `high_contrast`, `strong_focus_rings`, `reduced_motion`, `relaxed_spacing` |
| `ui` | `Value` (`{}`) | UI view preferences (console drawer height, expert mode toggle, etc.) |
