# Configuration & Mod Formats Reference

This document is the authoritative technical specification for every configuration file, environment override, mod packaging standard, and launcher state file managed by **GTA6HUST Launcher**. Every path, precedence rule, validation bound, and format detail below is verified directly against the launcher source (`src/core/*` and `src/services/*`).

---

## Table of Contents

1. [Directory Topology & Write-Protection Boundaries](#1-directory-topology--write-protection-boundaries)
2. [`settings.ini` (133-Key Graphics & DualSense Layout)](#2-settingsini-133-key-graphics--dualsense-layout)
3. [Root `.txt` CRLF Files, Environment Parity & Traps](#3-root-txt-crlf-files-environment-parity--traps)
4. [`bin\truekeys.ini` (25-Section AST & Synthetic `F13..F23` Plumbing)](#4-bintruekeysini-25-section-ast--synthetic-f13f23-plumbing)
5. [`bindings.ini` (Hustler Built-In KBM & Safe Mode)](#5-bindingsini-hustler-built-in-kbm--safe-mode)
6. [Mod Configuration Files & 4-Dialect Key Mapping](#6-mod-configuration-files--4-dialect-key-mapping)
7. [6-Layer Mod Ecosystem, `.vmod` Spec & Quarantine Rules](#7-6-layer-mod-ecosystem-vmod-spec--quarantine-rules)
8. [Portable `.launcher\` State Schemas](#8-portable-launcher-state-schemas)

---

## 1. Directory Topology & Write-Protection Boundaries

By default, the launcher resolves `<ROOT>` to the GTA6HUST port root (the directory containing `PLAY.cmd` or `bin\larp.exe`), or the explicit directory passed via `--root <dir>`.

- **Standard Portable Mode**: `<KEEP> = <ROOT>`.
- **`.larp-root` Mode**: If `<ROOT>\.larp-root` exists, `<KEEP>` automatically redirects to `%LOCALAPPDATA%\Hustler` (matching `PLAY.cmd`), moving `console.txt`, `rays.txt`, `dlss-preset.txt`, `rr-preset.txt`, `data\`, `data-series-s\`, `cache\`, and `logs\` into `<KEEP>`.

```text
<ROOT>\                                # e.g. H:\GTA6HUST\
├── GTA6HUST-Launcher.exe              # Standalone pure-native Rust binary
├── PLAY.cmd                           # READ-ONLY (never modified by launcher)
├── game-dir.txt                       # CRLF path to <game-dir>
├── console.txt                        # CRLF: "x" or "s" (in <KEEP>)
├── rays.txt                           # CRLF: "y" or "n" (in <KEEP>)
├── dlss-preset.txt                    # CRLF: "a" | "j" | "k" | "l" | "m" (in <KEEP>)
├── rr-preset.txt                      # CRLF: "a" | "d" | "e" | "f" (in <KEEP>)
├── bindings.ini                       # Hustler built-in KBM (flat INI, CRLF)
├── data\7952987A\                     # Series X profile (<KEEP>\data\7952987A\)
│   ├── settings.ini                   # 133-key graphics & DualSense settings (LF)
│   ├── saves\                         # Isolated Series X saves
│   ├── playing                        # Exclusive kernel DELETE_ON_CLOSE lock
│   ├── lost-with.txt                  # Last crash/device-lost reason (read-only)
│   └── crashes.log                    # Crash log (read-only)
├── data-series-s\7952987A\            # Series S profile (<KEEP>\data-series-s\7952987A\)
│   ├── settings.ini                   # Bootstrapped with 1920x1080 on first edit/launch
│   ├── saves\                         # Isolated Series S saves
│   └── playing
├── cache\                             # Shared caches (<KEEP>\cache\)
│   ├── pipelines\pc\                  # PSO pipeline cache (pipelines.bin, ready-*.bin, collected*.txt)
│   └── dstorage\                      # DirectStorage unpacked texture cache (NEVER deleted by shader rebuild)
├── logs\                              # Launch logs (<KEEP>\logs\)
│   ├── play.log                       # Current/latest run stdout+stderr tee
│   └── play-before.log                # Previous run rotated copy
├── bin\
│   ├── larp.exe, hustler.exe, hustler_game.dll, shadermaker.exe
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
├── backups\                           # READ-ONLY legacy user backups (e.g. truekeys.ini.before-w4.bak)
├── source\                            # READ-ONLY port source tree
└── .launcher\                         # Portable launcher state on same NTFS volume
    ├── launcher-prefs.json
    ├── runners.json
    ├── mods-registry.json
    ├── crash-recovery.json            # Ephemeral; exists ONLY during Full Vanilla Bypass
    ├── safe-bindings.ini              # Zero-mutation Safe Mode KBM config
    ├── baselines\                     # Immutable first-edit backups
    ├── backups\                       # Auto (max 50 pruned) & manual timestamped bundles
    ├── snapshots\                     # Transactional mod install/uninstall rollback bundles
    ├── staging\                       # Ephemeral mod staging before commit
    └── disabled-staging\              # Quarantine for recursive-scan mods (mods/stream/, mods/textures/)
```

### Hard Zero-Touch Protected Paths

Enforced inside `LauncherPaths::assert_writable_launcher_target()` and `LauncherPaths::assert_not_inside_game_dir()` before every single file write, rename, or delete:

| Protected Path | Policy | Error Code |
|---|---|---|
| `<game-dir>\**` (from `game-dir.txt`) | Strictly **read-only** (only read for `game_scarlett_master.exe` / `shaders.rpf` validation and cover art `xbs_splash.png`, `xbs_logo_480.png`, `xbs_logo_150.png`) | `EXTERNAL_GAME_FILES` |
| `<ROOT>\PLAY.cmd` | Never modified | `VALIDATION` |
| `<ROOT>\source\**` | Never modified | `VALIDATION` |
| `<ROOT>\backups\**` | Read-only legacy vault (`truekeys.ini.before-w4.bak` can be diffed/restored to `bin\truekeys.ini`, never deleted) | `VALIDATION` |
| `<ROOT>\bin\.backup\**` & `<ROOT>\bin\plugins\.backup\**` | Never modified | `VALIDATION` |
| `<ROOT>\bin\.vise-install-manifest.json` | Read-only VISE Core Integrity Doctor baseline | `VALIDATION` |
| `<ROOT>\bin\profiles\**` | Never modified | `VALIDATION` |

---

## 2. `settings.ini` (133-Key Graphics & DualSense Layout)

Located per console profile at:
- Series X: `<KEEP>\data\7952987A\settings.ini`
- Series S: `<KEEP>\data-series-s\7952987A\settings.ini`

### Exact Key Breakdown (`133` Total Keys)

Verified directly against `src/services/graphics/schema.rs` (matching `hustler` `larp-game/src/settings.rs:429-1280`):

| Section / Category | Key Count | Details |
|---|---:|---|
| `[picture]` — Display & HDR | 10 | `resolution`, `display_mode`, `output_size`, `live_vsync`, `hdr`, `hdr_max_nits`, `hdr_paper_white`, `hdr_shadows`, `hdr_highlights`, `frame_rate` |
| `[picture]` — Upscaling, DLSS, RR, NR, FG & Latency | 11 active + 1 `idle` | `upscaler`, `upscaler_mode`, `upscaler_sharpening`, `upscaler_sharpener`, `ray_reconstruction`, `neural_rendering`, `neural_rendering_scale`, `frame_generation`, `stay_under_screen`, `reflex`, `frame_warp` (+ idle: `frame_generator`) |
| `[picture]` — Textures & Shadows | 4 | `sharper_textures`, `texture_detail`, `sun_shadow_sharpness`, `shadow_soft_shadows` |
| `[picture]` — Camera, Post-FX, World & Overlay | 21 active + 2 `idle` | `depth_of_field`, `first_person`, `first_person_fov` (`60..=120`, 61 values), `vignette`, `aim_vignette`, `dark_edges`, `heat_haze`, `darkening_strength`, `screen_overlay`, `lens_flare`, `color_temperature`, `draw_scale`, `crowd_density`, `traffic_density`, `taa`, `motion_blur`, `motion_blur_limit`, `motion_blur_scale`, `gamma` (`0..=30`), `panel_scale`, `panel_side` (+ idle: `scaling_mode`, `sync_interval`) |
| `[picture]` — DualSense Controller | 4 | `ds_speed_limiter`, `ds_haptics_gain`, `ds_speaker`, `ds_police_radio` (edited in Controls Lab; preserved untouched when Graphics Studio resets defaults unless `include_dualsense = true`) |
| `[untested]` — Engine Quality, RT, Shadows, Streaming & LOD | 80 | `engine_rt` (8), `engine_quality` (30), `engine_shadows` (9), `engine_streaming` (18, incl. 4 `no_reader` keys: `desired_fps`, `graphics_quality_preset`, `texture_quality`, `sharpen_intensity`), `engine_lod` (15-key LOD matrix) |
| **Total** | **133** | **`53` `[picture]` + `80` `[untested]`** (`126` active Graphics Studio + `4` DualSense + `3` preserved `idle`) |

### Flat-Precedence Rule (`FlatWithSectionHints`) & `shadow_soft_shadows`

Hustler's own `settings.ini` parser (`hustler-pc/src/settings/file.rs:77-83`) parses `settings.ini` **flat across the entire file with last-occurrence-wins (`rposition`) semantics**, ignoring INI section boundaries when looking up a key.

Legacy `settings.ini` files frequently contain `shadow_soft_shadows = ultra` placed under `[untested]` even though modern Hustler categorizes it on the `[picture]` page. If a naive section-scoped patcher inserted `shadow_soft_shadows = 75%` under `[picture]` while leaving `shadow_soft_shadows = ultra` further down under `[untested]`, Hustler's `rposition` lookup would silently read `ultra` and discard the user's edit!

To guarantee zero shadowing bugs, the launcher patches `settings.ini` with `IniPatchMode::FlatWithSectionHints`:
1. Scans the entire file for any existing line matching the key (case-insensitive).
2. If found anywhere, replaces the **last matching line in-place**, preserving indentation, key case, separator (` = ` vs `=`), and inline comments (`;` / `#`).
3. Only if the key is absent file-wide does it insert a new line under the schema's hinted section (`[picture]` or `[untested]`).
4. Legacy string values for `shadow_soft_shadows` are automatically normalized on read and write:
   - `low` → `0%`
   - `medium` → `35%`
   - `high` / `ultra` → `100%`
   - Valid percentage steps: `0%`, `5%`, `10%`, …, `100%` (21 steps).

### Series S Bootstrap Template

Whenever a user edits or launches the **Series S** profile before `data-series-s\7952987A\settings.ini` exists on disk, the launcher first seeds the exact `PLAY.cmd:157-161` bootstrap file (LF line endings):

```ini
; The settings with the Series S. F10 in the game changes them.
[picture]
resolution = 1920x1080
```

This ensures editing a single option (such as `frame_rate = 60`) on a fresh Series S profile never loses the `1920x1080` Series S default resolution.

### `ApplyWhen` In-Game F10 Timing Semantics

| Value | Meaning in In-Game F10 Overlay | Launcher Behavior |
|---|---|---|
| `now` | Applies live immediately in F10 | Saved cleanly when game is closed (`423 LOCKED` while running) |
| `reset` | Triggers engine renderer resource rebuild in F10 | Saved cleanly when game is closed |
| `start` | Read once at startup (`resolution`, `hdr`, `aim_vignette`, `reflection_quality`) | Saved cleanly when game is closed |
| `start_to_enable` | Must be `on` at startup to arm hooks (`ray_reconstruction`), but stays unlocked in F10 to toggle `off` live | Syncs `rays.txt` from active console; launcher omits `LARP_RR` by default |

---

## 3. Root `.txt` CRLF Files, Environment Parity & Traps

All single-value port control files are written with **strict Windows CRLF (`\r\n`)** line endings via `ini_patch::format_root_txt()` for 100% compatibility with `PLAY.cmd`:

| File | Location | Valid Values | Purpose |
|---|---|---|---|
| `game-dir.txt` | `<ROOT>` | Absolute path (no trailing `\`, no quotes) | Points to read-only GTA VI game copy containing `game_scarlett_master.exe` and `shaders.rpf` |
| `console.txt` | `<KEEP>` | `x` or `s` | Active Xbox profile (`data\` vs `data-series-s\`) |
| `rays.txt` | `<KEEP>` | `y` or `n` | Mirror of the active console's `ray_reconstruction` setting (`on` → `y`, `off`/`default` → `n`) |
| `dlss-preset.txt` | `<KEEP>` | `a`, `j`, `k`, `l`, `m` | DLSS Super Resolution model preset (`a` = Auto) |
| `rr-preset.txt` | `<KEEP>` | `a`, `d`, `e`, `f` | DLSS Ray Reconstruction model preset (`a` = Auto) |
| `bin\made.txt` | `<ROOT>\bin` | Integer release number (e.g. `6`) | Compared against `set "RELEASE=<N>"` dynamically parsed from `PLAY.cmd` |

### Critical Trap #1: Never Pass `LARP_DLSS_PRESET=a` or `LARP_DLSS_RR_PRESET=a`

In `dlss-preset.txt` and `rr-preset.txt`, the letter `a` means **Auto** (`PLAY.cmd` omits the env var when the file contains `a`). Inside Hustler's runtime (`dlss.rs:119`), however, setting `LARP_DLSS_PRESET=a` or `LARP_DLSS_RR_PRESET=a` in the process environment is parsed as **Preset A (enum value `1`)**, forcing an outdated DLSS model instead of NVIDIA's Auto selection (`K` for DLAA–Balanced, `M` for Performance, `L` for Ultra Performance; `F` for Ray Reconstruction).

Therefore, `build_launch_env()` enforces two strict guards:
1. When `dlss-preset.txt` or `rr-preset.txt` reads `a`, the corresponding `LARP_DLSS_PRESET` / `LARP_DLSS_RR_PRESET` variable is **omitted completely**.
2. Even if a user enters `LARP_DLSS_PRESET=a` or `LARP_DLSS_RR_PRESET=a` in `env_overrides`, `apply_env_override()` explicitly removes that key rather than passing `"a"`.

### Critical Trap #2: `LARP_RR` Environment Locking vs F10

Passing `LARP_RR=on` or `LARP_RR=off` in the process environment locks the Ray Reconstruction toggle inside Hustler's F10 overlay. By default (`prefs.lock_larp_rr_env = false`), the launcher **omits `LARP_RR`** so `settings.ini` controls initial startup while F10 remains unlocked to disable Ray Reconstruction live during play. Power users who want `PLAY.cmd`'s strict env lock can enable `lock_larp_rr_env` in Graphics Studio → Launch Env.

Furthermore, switching console tiers (`launch:set_console_tier`) or editing graphics settings syncs `rays.txt` **strictly from the active console's `settings.ini`** — editing Series S while Series X is active never overwrites Series X's `rays.txt`.

### `%TEMP%` NGX Crash Markers

Hustler writes two crash-guard marker files inside `%TEMP%` if an experimental RTX 50 feature crashes mid-session:
- `%TEMP%\hustler_dlssnr_ngxf18.marker` — Auto-disables **DLSS 5 Neural Rendering** (`neural_rendering`) on subsequent launches until cleared.
- `%TEMP%\hustler_framewarp_ngxf15.marker` — Auto-disables **Reflex 2 Frame Warp** (`frame_warp`) on subsequent launches until cleared.

`launch:clear_crash_marker` enforces a strict 2-file allowlist and refuses any other path.

---

## 4. `bin\truekeys.ini` (25-Section AST & Synthetic `F13..F23` Plumbing)

`bin\truekeys.ini` is the configuration file for **TrueKeys** (`bin\mods\truekeys.dll`), which attaches native PC keyboard/mouse input directly to GTA VI's internal `INPUT_*` actions without pretending to be a gamepad.

Because `truekeys.ini` has non-standard semantics that break generic INI parsers, `src/services/controls/truekeys.rs` implements a dedicated **lossless span-based AST (`TrueKeysDoc`)** preserving UTF-8 BOM, CRLF/LF endings, blank lines, inline `#` comments, exact `=` spacing, duplicate keys in `[native]`, and `# >>> generated` blocks byte-for-byte on untouched lines.

### All 25 Sections & Inheritance Hierarchy

Sections use `[child : parent]` inheritance or `[layer : -]` standalone layer notation:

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

Each binding line has the form `Key = <token1> <token2> ...  # optional inline comment`:

| Syntax | Meaning |
|---|---|
| `ACTION` | Game `INPUT_` action name without the `INPUT_` prefix (held = `1.0`) |
| `ACTION*v` | Scaled/signed value (e.g. `MOVE_UD*-1`, `VEH_ACCELERATE*level` using trigger pressure meter) |
| `@GROUP` | Expands a macro list from `[groups]` (e.g. `@LS_UP`, `@PITCH_DOWN`) |
| `tap:X` / `tap(a-b):X` | Fires `X` for `tap_ms` (or `a..b` ms window) on key press |
| `short:X` / `short(a-b):X` | Fires `X` on release if released before `hold_ms` |
| `hold:X` | Fires `X` while held past `hold_ms` (suppresses `short:`) |
| `key:K` | Aliases physical key to a `[native]` key `K` (frequently a synthetic `F13..F23`) |
| `weapon:N` / `weapon:next` / `weapon:prev` | Cycles weapon slots `1..6` or next/previous firearm |
| `pad:X` | Synthesizes one of 24 pad inputs (`A`, `B`, `X`, `Y`, `LB`, `RB`, `LS`, `RS`, `UP`, `DOWN`, `LEFT`, `RIGHT`, `MENU`, `VIEW`, `LT`, `RT`, `LS_UP..RS_RIGHT`) |
| `layer:<name>` / `toggle:layer:<name>` | Activates or toggles a TrueKeys overlay layer (e.g. `layer:talk`, `toggle:layer:radio`) |
| `Key =` (empty RHS) | Explicitly suppresses parent section fallback |

### Additive Duplicate Keys & `# >>> generated` Block in `[native]`

1. **Additive Duplicates**: Unlike state sections (where a duplicate key overrides the earlier line), `[native]` allows the **same physical key on multiple lines** (e.g., `Space = JUMP` plus `Space = VEH_HANDBRAKE ...`). All lines accumulate.
2. **Generated Boundaries**: Everything between `# >>> generated ...` and `# <<< generated` inside `[native]` is auto-generated from the game's binding table.
   - New lines added to `[native]` via Expert Mode are automatically inserted **above `# >>> generated`** so user edits stay out of generated blocks.
   - Editing or deleting lines inside `# >>> generated` requires explicit `force_generated: true` confirmation in Expert Mode.

### Synthetic `F13..F23` Plumbing & 77 Atomic Simple-Mode Descriptors

TrueKeys uses virtual keys **`F13`–`F23`** (`VK 0x7C..0x86`) as internal synthetic native plumbing keys so a single physical key can drive complex split/dual behaviors across multiple states without colliding with physical keyboard keys.

The launcher exposes **77 atomic Simple-Mode `ActionBindingDescriptor`s** across 4 descriptor strategies (`DirectNativeToken`, `SectionKey`, `PairedNativeAndAlias`, `MultiSectionAlias`) so rebinding a physical key automatically updates every linked section while keeping the `F13..F23` plumbing intact:

| Action | Synthetic Plumbing | Linked Sections Updated Atomically |
|---|---|---|
| **Weapon Wheel** (`weapon_wheel`) | `F13` (`FRONTEND_LB GAME_MENU_TAB_LEFT`) | `[native]` `OPEN_WHEEL_MENU`, `[common]` `key:F13`, and `[foot]` holster `tap:key:<wheel_key>` |
| **Focus / Special Ability** (`focus_mode`) | `F14` (`SPECIAL_ABILITY` dual-key) | `[native]` physical `SPECIAL_ABILITY` + `[common]` `key:F14` (leaving `F14 = SPECIAL_ABILITY` untouched!) |
| **Switch Camera Shoulder** (`switch_shoulder`) | `F16` (`SWITCH_SHOULDER`) | `[aim]` `key:F16` |
| **Scope Zoom In / Out** (`scope_zoom_in`, `scope_zoom_out`) | `F17` / `F18` | `[aim]` `key:F17`, `key:F18` |
| **Aim Down Sights** (`aim_down_sight`) | `F19` | `[aim]` `key:F19` |
| **Switch Camera View** (`camera_view`) | `F20` | `[common]` `key:F20` |
| **Interact / Pickup / Loot / Carry** (`interact_loot_carry`) | `F21` (short pickup) & `F22` (context/loot/hold) | Synchronizes `[native]`, `[common]`, `[foot]` (`short(0-80):key:F21 short(115-195):key:F22 hold:key:F22`), `[vehicle]` (`key:F22 layer:talk`), `[heli]`, and `[plane]` |
| **Reload / Grapple / Melee** (`reload_melee`) | `F23` (`MELEE_ATTACK`) | `[native]` `RELOAD` + `[foot]` `key:F23` |
| **Aim / Lock-On** (`aim`) | — | `[native]` `AIM` + `[options]` `aim_key` |

If a user manually edited `truekeys.ini` so a paired binding diverged across sections, Simple Mode marks it `custom_fallback: true` (returning `409 Conflict` if rebinding via Simple Mode) and directs the user to **Expert Mode** so custom plumbing is never clobbered.

### Auxiliary TrueKeys Files
- `bin\truekeys-status.txt`: Written on every game boot and live reload (`version`, `loads`, `problems`, plus diagnostic problem lines). Read after live saves to verify `problems 0`.
- `bin\truekeys-names-1.txt`: Optional `INPUT_*` action scan dump used to power autocomplete in Expert Mode.

---

## 5. `bindings.ini` (Hustler Built-In KBM & Safe Mode)

Located at `<ROOT>\bindings.ini` (flat INI, CRLF, patched via `IniPatchMode::Flat`).

- **15 Options**: `Enabled`, `NativeAim`, `AimSensitivity` (alias `MouseSensitivity`), `Sensitivity`, `InvertY`, `MenuMouse`, `Prompts`, `AutoPadLayout`, `KeyboardDriving`, `GasRiseMs`, `GasFallMs`, `VehicleAutoCenter`, `NativeActions`, `WheelWeaponSwitch`, `SprintMode`.
- **4 Restart-Only Keys (`RESTART_ONLY_KEYS`)**: `Enabled`, `NativeAim`, `MenuMouse`, `Prompts` — strictly locked (`423 LOCKED`) whenever the game is running, even when Live-Reload Controls is unlocked.
- **40 Control Slots**: Movement (`MoveUp/Down/Left/Right`, `Sprint`), Gamepad/Combat (`RT`, `LT`, `A`, `B`, `X`, `Y`, `LB`, `RB`, `LS`, `RS`, `Focus`, `Menu`, `View`, `DpadUp/Down/Left/Right`), Vehicle (`Horn`, `Handbrake`, `Headlights`, `VehicleAim`, `Nitro`), Aircraft (`AircraftYawLeft/Right`, `AircraftPitchForward/Back`, `AircraftGear`), Native Actions (`QuickThrow`, `SwitchShoulder`, `Dive`), and Minigame (`RightStickMouse`, `LookUp/Down/Left/Right`).
- **Reserved Keys**: `F5`–`F10` (`VK 0x74..0x79`) are hard-blocked in `bindings.ini` (matching `hustler-input/src/keys.rs:32`).
- **3-Way KBM Arbitration**:
  - When `bin\mods\truekeys.dll` is active, `bindings.ini` MUST have `Enabled = 0`.
  - When Hustler Built-In KBM is active, `bin\mods\truekeys.dll` is moved to `bin\mods\.disabled\truekeys.dll` and `bindings.ini` has `Enabled = 1`.
  - `bin\plugins\vise-mnk.asi` automatically stays in **Standby** unless `bin\plugins\vise-mnk.ini` explicitly sets `enabled = 1`.
- **Zero-Mutation Safe Mode KBM**:
  - When launching **No Hustler Native Mods** (`LARP_NO_MODS=1`) or **Full Vanilla Bypass** while `bindings.ini` has `Enabled = 0`, TrueKeys will not load. Instead of mutating `<ROOT>\bindings.ini`, the launcher writes `.launcher\safe-bindings.ini` (`Enabled = 1`, `NativeAim = 1`, `MenuMouse = 1`) and passes `LARP_MNK_BINDINGS=<ROOT>\.launcher\safe-bindings.ini` to the game process.

---

## 6. Mod Configuration Files & 4-Dialect Key Mapping

### 4-Dialect Key Formatting Table (`src/services/controls/vk_map.rs`)

Different GTA VI mods parse key names in four incompatible dialects. The launcher's unified `KEY_TABLE` automatically converts captured inputs into the exact syntax required by each target file:

| Physical Key | Win32 VK (Hex) | `truekeys_name` (`truekeys.ini`) | `hustler_name` (`bindings.ini`) | `kerosene_name` (`Kerosene\settings.ini`) | `vk_decimal` (`ViceHook.ini` / `DrivingOverhaul.ini`) |
|---|---|---|---|---|---|
| Scroll Lock | `0x91` | `ScrollLock` | `0x91` | `Scroll Lock` | `145` |
| Page Up | `0x21` | `PageUp` | `PageUp` | `Page Up` | `33` |
| Page Down | `0x22` | `PageDown` | `PageDown` | `Page Down` | `34` |
| Numpad 9 | `0x69` | `Num9` | `Num9` | `Num 9` | `105` |
| Numpad `*` | `0x6A` | `NumMultiply` | `0x6A` | `Num *` | `106` |
| Left Shift | `0xA0` | `LShift` | `LShift` | *(not standalone)* | `160` |
| Mouse 4 (Back) | `0x05` | `Mouse4` | `Mouse4` | *(not standalone)* | `5` |
| Wheel Up | `0x0E` *(pseudo)* | `WheelUp` | `WheelUp` | *(rejected)* | *(rejected — not a real VK)* |
| `F13`–`F23` | `0x7C..0x86` | `F13`..`F23` *(synthetic)* | *(rejected)* | *(rejected)* | *(rejected)* |

### Known Editable Mod Configurations (17 Registered Files)

| File (Root-Relative) | Format & Patch Mode | Default EOL | Live Reload? | Validation & Special Rules |
|---|---|---|---|---|
| `bin/vise.ini` | INI (`SectionScoped`) | LF | No | Enforces strict bounds: `tick_hz` `1..240`, `poll_interval_ms` `5..1000`, `overlay_init_delay_ms` `0..120000`, `text_label_max_overrides` `1..1024`, `text_label_store_kib` `64..1024`, `max_scripts` `1..256`, `max_source_bytes` `4096..1048576`, `max_storage_bytes` `4096..1048576`, `max_memory_bytes` `8388608..33554432`, `frame_gen_compat` ∈ `{auto, safe, off}`, `game_tick` ∈ `{frame, fixed}`, `log_level` ∈ `{trace, debug, info, warn, error}`. Cross-checks DLSS Frame Gen against `frame_gen_compat`. |
| `bin/ViceHook.ini` | INI (`SectionScoped`, `[keys]`) | CRLF | No | `reload_key` (default `145` = ScrollLock) & optional `console_key` **MUST** be decimal Win32 VK integers `0..255` because ViceHook reads them with Win32 `GetPrivateProfileIntW` (string names like `Insert` silently evaluate to `0`!). |
| `bin/plugins/DrivingOverhaul.ini` | INI (`Flat`) | CRLF | No | 4 decimal VK keys (`upshift_key=36` Home, `downshift_key=35` End, `hood_cam_key=113` F2, `hud_key=116` F5) + 5 pad button indices `0..10` (`mode_button`, `tc_button`, `sc_button`, `upshift_pad`, `downshift_pad`, where `0=Off`, `1=A..4=Y`, `5=LB`, `6=RB`, `7..10=D-Pad`). |
| `bin/plugins/Kerosene/settings.ini` | INI (`Flat`) | LF | **Game-Closed Only** | 14 standalone hotkeys (blocks `W/A/S/D`, modifiers, mouse, `F13+`; `menu_key` cannot be `none`, `auto` resolves to `F4` under Hustler/CNF), 15 two-button pad combos (`A/B/X/Y/LB/RB/LT/RT/LS/RS/View/Menu/Up/Down/Left/Right`, warns on `RB+Right` ViceMenu collision), `pad_combo_window` (`30..1500` ms, default `150`), and `keybind.<N> = <chord>|<pad_combo>|<when 0..2>|<keep_from_game 0..1>|<page>|<row>` macros. |
| `bin/plugins/WardrobeStudio.ini` | INI (`SectionScoped`, `[Shop]`) | CRLF | No | `mouse_zoom` (`0..1`), `turn_keys_block` (`0..1`), `turn_keys_guard` (`0..1`), `truekeys_arrows` (`0..2`). |
| `bin/scripts/nofilter.luau` | Luau Table (`patch_luau_settings_table`) | LF | Yes (when `enable_luau_watch=true`) | Surgically patches fields inside `local SETTINGS = { ... }` (`vignette`, `colour_filter`, `film_grain`, `lens_effects`, `heat_haze` as `true`/`false`/`0.0..=1.0`, and `compare_key` as quoted string e.g. `"F12"`), preserving all surrounding Luau code, commas, indentation, and `--` comments. |
| `bin/mods/mandy-voice.ini` | INI (`SectionScoped`) | CRLF | Partial | Hot-reloadable EXCEPT restart-only keys `hook_files`, `kernel_hook`, `probe` (blocked with `423 LOCKED` while running; raw edits also blocked while running). |
| `bin/mods/Motels.ini` | INI (`SectionScoped`) | CRLF | Yes | Opt-in live reload supported. |
| `bin/mods/rvcamp.ini` | INI (`SectionScoped`) | CRLF | Yes | Opt-in live reload supported. |
| `bin/plugins/GunEcho.ini` | INI (`SectionScoped`) | CRLF | Yes | Opt-in live reload supported. |
| `bin/plugins/karma.ini` | INI (`SectionScoped`) | CRLF | Yes | Opt-in live reload supported. |
| `bin/plugins/protagonist-swap.ini` | INI (`Flat`) | CRLF | Yes | Opt-in live reload supported. |
| `bin/plugins/AutoIndicators/AutoIndicators.ini` | INI (`SectionScoped`) | CRLF | Yes | Opt-in live reload supported. |
| `bin/plugins/ImmersiveLights/ImmersiveLights.ini` | INI (`SectionScoped`) | CRLF | Yes | Opt-in live reload supported. |
| `bin/plugins/IncreasedStashBag.ini` | INI (`SectionScoped`) | CRLF | No | Restart-only. |
| `bin/plugins/NativeQuit.ini` | INI (`Flat`) | CRLF | No | Restart-only. |
| `bin/plugins/trunk_outfits.txt` | Key=Value (`Flat`) | CRLF | No | `trunk_outfits` (`5..200`), `trunk_accessories` (`3..30`). |

---

## 7. 6-Layer Mod Ecosystem, `.vmod` Spec & Quarantine Rules

### The 6 Discovery Layers

`services::mods::discovery::discover_and_reconcile()` performs a strictly read-only scan across six distinct layers and groups companion files into unified multi-layer bundles (*VISE Core*, *Wardrobe Studio*, *Vice Hustling*, *Mandy's ReLove*, *PhoneKit*, *Leonida Estates*, *Bank Heist Mod*, *Karma Control*, *Vice Dealerships*, *TrueKeys*, *Kerosene*, *Homestead*, plus standalone plugins/scripts/packages/assets):

1. **Hustler Native Mods** (`bin\mods\*.dll`, `*.asi`) — Loaded directly by `larp.exe` unless `LARP_NO_MODS=1`.
2. **VISE Core & Bundled Plugins** (`bin\.vise-install-manifest.json`, `bin\vise-bundle.json`, `bin\xinput1_4.dll`, `bin\vise_core.dll`, `bin\ViceHook.dll`, and bundled `bin\plugins\vise-*.asi`).
3. **VISE / SHVI / ViceHook Plugins** (`bin\plugins\*.asi` and companion subdirs/configs).
4. **VISE Luau Scripts** (`bin\scripts\*.luau`, shared `bin\scripts\lib\`, and preserved user state in `bin\scripts\.data\`).
5. **VISE Folder Packages & `.vmod` Archives** (`bin\packages\<id>\vise.mod.json` and `bin\.vise-mods-manifest.json`).
6. **Streaming & Texture Overlays + External Manifests** (`bin\mods\stream\`, `bin\mods\textures\*.dgtex`, and external `<game>` manifests such as `bin\mods\WardrobeStudio-setup-state.json`).

### Pure-Rust PE64/PE32 Binary Classification (`pelite`)

When staging loose `.asi` / `.dll` files or generic `.zip` / `.7z` archives, `services::mods::pe_inspect` parses PE headers in pure Rust (zero execution, zero OS loader calls):

| Detected Signature | `PeClassification` | Recommended Destination |
|---|---|---|
| Exports `vise_plugin_init` | `vise_plugin` | `bin\plugins\` (automatic) |
| Exports `shvi_plugin_load` | `shvi_compat` | `bin\plugins\` (automatic) |
| Imports `ViceHook.dll` | `vice_hook_compat` | `bin\plugins\` (automatic) |
| Valid PE without above symbols, `.dll` ext | `native_dll` | `bin\mods\` (automatic) |
| Valid PE without above symbols, `.asi` ext | `native_dll` | **`prompt`** (user chooses `bin\plugins\` vs `bin\mods\`, e.g. `mandy-voice.asi`) |
| `RSC8` magic (`0x38435352`) or `.zft`/`.zdr`/`.ztd`/`.zcd`/`.zdd`/`.zbn`/`.zmap`/`.ztyp`/`.zmt`/`.zpt`/`.znd` | *(streaming asset)* | `bin\mods\stream\` (triggers inactive `vise-vfs` warning if `vise-vfs.asi` is disabled) |
| `.dgtex` | *(texture override)* | `bin\mods\textures\` (triggers inactive `vise-textures` warning if `vise-textures.asi` is disabled) |

Core runtime binaries (`xinput1_4.dll`, `vise_core.dll`, `ViceHook.dll`, `hustler_game.dll`, `hustler.exe`, `larp.exe`, `shadermaker.exe`, `D3D12Core.dll`, `D3D12SDKLayers.dll`, `nvngx_*.dll`, `sl.interposer.dll`, `amd_fidelityfx_loader_xbox_original.dll`) are **hard-blocked** from mod installer overwrite.

### `.vmod` Package Format (`vise.vmod.v1`)

Matches `bin\tools\vise-manage.py` 1:1:

- **Container**: Standard ZIP archive with a top-level UTF-8 (no BOM) `vmod.json`.
- **Limits**: Max `512` files, `1 MiB` `vmod.json`, `128 MiB` per entry, `256 MiB` total uncompressed, max `250` bytes per relative path (`VFS_MAX_LOCAL_PATH_BYTES`).
- **Path Security**: Rejects absolute paths, drive letters, `..` traversal (Zip-Slip), symlinks (`0o120000`), special POSIX files, encrypted entries, NUL/control bytes, Windows illegal characters (`?*"<>|`), Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1..9`, `LPT1..9`), hidden segments (`.` prefix), `.data` segments, and case-colliding entries.
- **Allowed Payload Prefixes**: Strictly `scripts/...`, `plugins/<file>` (top-level), `plugins/locales/...`, and `mods/stream/...`.
- **`vmod.json` Schema**:
  ```json
  {
    "schema": "vise.vmod.v1",
    "id": "my-mod-id",
    "name": "My Mod",
    "version": "1.2.0",
    "author": "Author",
    "min_vise_version": "0.9.8",
    "depends": [],
    "files": {
      "scripts/my_mod.luau": "<64-char-lowercase-sha256>"
    }
  }
  ```
- **Verification**: Every payload entry's SHA-256 must match `vmod.json` verbatim, and `min_vise_version` is verified against `bin\vise-bundle.json`.

### `bin\.vise-mods-manifest.json` (`vise.mods-manifest.v1`)

Tracks installed `.vmod` packages compatibly with `vise-manage.py`:
- **On Disable**: The `.vmod` record is **preserved** inside `.vise-mods-manifest.json` while entry files move to `.disabled/` or `.launcher/disabled-staging/`.
- **On Uninstall**: The record is removed; when the `mods` array becomes empty, `.vise-mods-manifest.json` is deleted cleanly.

### Non-Destructive Toggle Modes: `.disabled/` vs `.launcher\disabled-staging\`

| `ToggleMode` | Used For | Disabled Location | Why |
|---|---|---|---|
| `dot_disabled` | Top-level `bin\mods\*`, `bin\plugins\*`, `bin\scripts\*`, and whole `bin\packages\<id>\` folders | `bin\<layer>\.disabled\<name>` | Matches Hustler & VISE's native non-recursive loaders, which ignore `.disabled/` |
| `quarantine` | Files inside `bin\mods\stream\**` and `bin\mods\textures\**` | `<ROOT>\.launcher\disabled-staging\<mod_id>\<bin_rel>` | `vise-vfs` and `vise-textures` scan their directories **recursively** — a `.disabled/` subfolder inside `stream/` or `textures/` would still be loaded! |
| `stay` | Configs (`.ini`), `scripts\.data\`, asset subdirs, `<game>` files | Unchanged on disk | Preserves user settings and never touches read-only `<game>` files |

### External `<game>` Manifest Protection

Mods like **Wardrobe Studio** record external files installed into `<game-dir>` via `bin\mods\WardrobeStudio-setup-state.json` (containing `<game>/pack/...` entries).
- **Toggle Off**: Safely disables only the `bin\` entry points (`WardrobeStudioArchives.dll`, `WardrobeStudio.asi`), leaving `<game>` files 100% untouched.
- **Uninstall**: Hard-blocked with `ErrorCode::ExternalGameFiles`, displaying the official installer (`ws-setup`) and backup path so `<game>` is never left half-uninstalled.

---

## 8. Portable `.launcher\` State Schemas

All launcher-owned metadata lives inside `<ROOT>\.launcher\` on the same NTFS volume (enabling atomic `MoveFileExW` renames) and is created lazily only when a write occurs:

| File / Directory | Schema Identifier | Purpose |
|---|---|---|
| `.launcher\launcher-prefs.json` | `gta6hust.launcher_prefs.v1` | `env_overrides`, `lock_larp_rr_env` (default `false`), `graphics_presets[]`, UI preferences |
| `.launcher\runners.json` | `gta6hust.runners.v1` | `active_runner_id` (default `builtin-hustler`), `custom_runners[]`, `runner_overrides{}` |
| `.launcher\mods-registry.json` | `gta6hust.mods_registry.v1` | Reconciled `mods[]` records, `owned_files[]`, and `transactions[]` rollback log |
| `.launcher\crash-recovery.json` | *(ephemeral JSON)* | Written strictly BEFORE swapping `bin\xinput1_4.dll` → `xinput1_4.dll.off` in Full Vanilla Bypass; reconciled automatically on next startup if the launcher or system crashed mid-session |
| `.launcher\safe-bindings.ini` | Flat INI (CRLF) | Temporary `Enabled = 1` KBM file loaded via `LARP_MNK_BINDINGS` in Safe/Vanilla Mode |
| `.launcher\baselines\<slug>\` | `BackupManifest` (`kind: "baseline"`) | Immutable first-edit backup (`read_only: true`, `pinned: true`) |
| `.launcher\backups\<id>\` | `BackupManifest` (`kind: "auto" \| "manual"`) | Pre-write automatic snapshots (pruned to latest `50` unpinned) & pinned manual checkpoints |
| `.launcher\snapshots\<tx_id>\` | `BackupManifest` + `rollback.json` | Exact pre-install/pre-uninstall snapshot enabling 1-click `mods:rollback_tx` |
| `.launcher\diag-bundle-<ts>.zip` | Deflated ZIP | Diagnostic export (`preflight.json`, NUL-sanitized logs, key configs; zero game binaries/saves) |
