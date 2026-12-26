# GTA6HUST Launcher — User Guide

Welcome to **GTA6HUST Launcher**, a standalone pure-native Windows desktop launcher, configuration studio, multi-runner manager, shader rebuild utility, and 6-layer mod manager for the **GTA6HUST (Hustler)** PC port.

> **Zero Game Files Notice:** GTA6HUST Launcher never modifies, moves, or deletes anything inside your GTA VI game copy (`game-dir.txt`). All configuration edits happen strictly inside your port directory with automatic timestamped backups before every write.

---

## Table of Contents

1. [Installation & First Launch](#1-installation--first-launch)
2. [Launch Hub (`Home`)](#2-launch-hub-home)
3. [Shader Rebuild Studio](#3-shader-rebuild-studio)
4. [Runners Manager (`Runners`)](#4-runners-manager-runners)
5. [Graphics Studio (`Graphics`)](#5-graphics-studio-graphics)
6. [Controls & Bindings Lab (`Controls`)](#6-controls--bindings-lab-controls)
7. [Mod Manager & Installer (`Mods`)](#7-mod-manager--installer-mods)
8. [Diagnostics, Backups & Setup (`Diagnostics`)](#8-diagnostics-backups--setup-diagnostics)
9. [Safety Locks, Dirty-Close Guard & Troubleshooting](#9-safety-locks-dirty-close-guard--troubleshooting)

---

## 1. Installation & First Launch

1. Download `GTA6HUST-Launcher.exe` from the [GitHub Releases](https://github.com/Jhill1203/GTA6HUST-Launcher/releases) page (or build from source using [DEVELOPMENT.md](DEVELOPMENT.md)).
2. Place `GTA6HUST-Launcher.exe` in the root of your GTA6HUST port folder beside `PLAY.cmd` (for example, `H:\GTA6HUST\GTA6HUST-Launcher.exe`).
   - Alternatively, launch it from any folder with `--root <path-to-port>`.
3. Double-click `GTA6HUST-Launcher.exe` — no WebView2 installation, Node.js runtime, or administrator privileges are required.
4. **First-Time Port Setup**: If `game-dir.txt`, `bin\D3D12\D3D12Core.dll`, `bin\larp.exe`, or `bin\render.pack` are missing, the **Preflight Health Strip** highlights what is needed and lets you launch the built-in **Setup / Repair Wizard** (or open `PLAY.cmd setup` in a terminal).

### Persistent Navigation Sidebar
- **GTA VI Identity Card**: Displays your local `xbs_logo_480.png` thumbnail (read-only from `game-dir.txt`), Hustler Release number, and installed VISE version.
- **Console Tier & Active Runner Pill**: Shows whether **Series X** or **Series S** is active alongside your currently selected runner with a 1-click **Switch** shortcut.
- **Live Badges**: Unsaved draft dots (`●`), Control conflict counts, Mod warning counts, Diagnostics alert counts, and Graphics modified counts stay visible at a glance.
- **Pinned Bottom Dock**: Quick **PLAY GTA VI** button and collapsible **Live Console** toggle available from every view.

---

## 2. Launch Hub (`Home`)

The Launch Hub gives you immediate visibility into port readiness, save isolation, launch modes, and real-time launch output.

### Series X vs. Series S Save & Config Isolation
- **Xbox Series X (`data\7952987A\`)**: Full target profile with isolated `settings.ini` and `saves\`.
- **Xbox Series S (`data-series-s\7952987A\`)**: Lower-spec profile with its own isolated `settings.ini` (automatically bootstrapped with `resolution = 1920x1080` on first edit or launch) and `saves\`.
- **Atomic First-Run Save Copy**: When launching a profile whose `saves\` folder is empty while the other profile has saves, the launcher performs an atomic `saves.new → saves` copy matching `PLAY.cmd`, leaving your original saves untouched.
- **Cross-Console Playing Lock**: Built-in Hustler launches hold the opposite profile's `playing` lock (`FILE_FLAG_DELETE_ON_CLOSE`) so two console profiles cannot corrupt shared caches simultaneously.

### Launch Modes & Zero-Mutation Safe Mode KBM
Select your launch mode directly from the Launch Command Deck beside **PLAY GRAND THEFT AUTO VI**:

| Launch Mode | What It Does | When to Use It |
|---|---|---|
| **Standard Launch** | Full `PLAY.cmd` parity launch with all active Hustler native mods (`bin\mods\`) and VISE plugins/scripts (`bin\xinput1_4.dll`). | Everyday gameplay. |
| **No Hustler Native Mods (`LARP_NO_MODS=1`)** | Sets `LARP_NO_MODS=1` so `larp.exe` skips `bin\mods\*.dll`/`.asi` (including TrueKeys), while VISE plugins/scripts stay active. | Diagnosing crashes caused by native Hustler DLLs. |
| **Full Vanilla Bypass** *(built-in Hustler only)* | Sets `LARP_NO_MODS=1` **and** temporarily renames `bin\xinput1_4.dll` → `bin\xinput1_4.dll.off` for the duration of the session. Writes `.launcher\crash-recovery.json` **before** renaming so VISE restores automatically on exit — or on next launcher startup if the PC/game crashes. | Testing 100% unmodded baseline stability. |

**Zero-Mutation Safe Mode KBM**: When launching **No Hustler Native Mods** or **Full Vanilla Bypass** while `bindings.ini` has `Enabled = 0` (the normal TrueKeys setup), the confirmation dialog offers **Enable temporary Hustler Built-In KBM (zero-mutation)**. When enabled, the launcher passes `LARP_MNK_BINDINGS=.launcher\safe-bindings.ini` so you keep full keyboard/mouse control in Safe Mode without ever editing your real `bindings.ini`.

### Preflight Health Strip & 1-Click Repairs
Six live health chips inspect your port read-only on startup and after every game exit:
- **Game Copy (`game-dir.txt`)**: Verifies `game_scarlett_master.exe` and `shaders.rpf` exist.
- **Port Build (`bin\made.txt` vs `PLAY.cmd`)**: Checks that `larp.exe`, `hustler.exe`, `hustler_game.dll`, and `bin\made.txt` match the `RELEASE` in `PLAY.cmd`.
- **Shader Pack (`bin\render.pack`)**: Shows compiled size, shader pair count from `render.pack.txt`, and opens **Shader Rebuild Studio**.
- **Runtimes (`D3D12` + `NVIDIA` + `VC++`)**: Verifies Direct3D 12 Agility SDK `1.621.0` SHA-256 (`D3D12Core.dll`), all 10 core NVIDIA DLSS/Streamline DLLs, optional RTX 50 `nvngx_dlssnr.dll`/`nvngx_latewarp.dll`, and System32 VC++ runtime.
- **KBM Engine**: Shows active arbitration (`TrueKeys`, `Hustler Built-In`, or `Controller Only`).
- **Mods & VISE**: Summarizes active native mods, plugins, Luau scripts, and packages.

**Automatic Alert Banners with 1-Click Fixes**:
- **VISE Frame Gen Conflict**: If `frame_generation` is enabled in `settings.ini` while `bin\vise.ini` has `frame_gen_compat = off`, click **Fix (Set safe)** to patch `frame_gen_compat = safe` automatically.
- **Stale `%TEMP%` NGX Crash Markers**: Detects `hustler_dlssnr_ngxf18.marker` (DLSS 5 Neural Rendering) and `hustler_framewarp_ngxf15.marker` (Reflex 2 Frame Warp) with a 1-click **Clear Marker** button.

### Quick Launch Overrides & Live ANSI Console Drawer
- Quickly toggle **Ray Reconstruction** (`settings.ini` + `rays.txt`), **DLSS SR Preset** (`dlss-preset.txt`), **DLSS RR Preset** (`rr-preset.txt`), or apply a saved Graphics Preset right from the Hub.
- Open the resizable **Live Console** drawer at the bottom of the window to stream live ANSI-colored game output (`logs\play.log`) with live text filtering, **Follow** tail toggle, **Copy**, and **Clear**.

---

## 3. Shader Rebuild Studio

Open **Shader Rebuild Studio** from any of three entry points:
- **Launch Hub (`Home`)**: Click the **`SHADER PACK`** preflight chip or the **Rebuild Shaders** button in *Snapshots & Maintenance*.
- **Graphics Studio (`Graphics`)**: Click **Rebuild Shaders** in the top header toolbar.
- **Diagnostics & Backups (`Diagnostics`)**: Open the *Setup, Repair & Cache* tab and click **Rebuild Shaders & PSO Cache**.

### Live Telemetry Cards
Before running any build or cleanup, Shader Rebuild Studio inspects your port read-only and displays a 2×2 telemetry snapshot:
- **Shader Pack (`bin\render.pack`)**: Compiled pack size, last updated UTC timestamp, shader pair count and GPU vendor tag (`NVIDIA`, `AMD`, `Intel`) parsed from `bin\render.pack.txt`, and whether a `.bak` backup is present.
- **Source & Compiler (Read-Only)**: `<game-dir>\shaders.rpf` size, `bin\shadermaker.exe` status, and any queued resumable partial shader parts in `bin\render.making\` or `<KEEP>\cache\`.
- **PSO Pipeline Cache (`cache\pipelines\pc\`)**: Total cache size, count/size of clearable `pipelines.bin` & `ready-*.bin` files, and `collected*.txt` pipeline lists.
- **DirectStorage Cache (`cache\dstorage\`)**: Asset streaming cache size, marked **Protected** (never deleted by shader rebuilds or PSO clears).

### Three Operation Modes

1. **Incremental / Resume**
   - Runs `bin\shadermaker.exe make "<GAME>" "bin\render.pack" --cache "<KEEP>\cache" --threads <N>`, resuming partial work in `bin\render.making\` / `cache\` and compiling only newly seen pairs. Optional checkbox lets you clear the PSO cache before resuming.
2. **Clean Full Rebuild**
   - Removes stale shadermaker part files in `bin\render.making\` and `<KEEP>\cache\` (strictly preserving `cache\dstorage\`, `cache\pipelines\`, and `cache\images\`) and compiles a fresh `bin\render.pack` from `<game-dir>\shaders.rpf`.
   - **Backup & Auto-Restore Protection** *(Recommended, enabled by default)*: Renames your working `bin\render.pack` → `bin\render.pack.bak` (and `render.pack.txt` → `.bak`) before compiling. If you click **Cancel Build** or `shadermaker.exe` fails, the launcher terminates the compiler process tree and restores your working `render.pack` automatically. On success, the temporary `.bak` is cleaned up automatically.
   - **Also Clear PSO Pipeline Cache**: Optional checkbox to clear `pipelines.bin` & `ready-*.bin` alongside the clean build.
3. **Clear PSO Cache Only**
   - Instantly deletes top-level `pipelines.bin` and `ready-*.bin` (and optionally `collected*.txt` to force full pipeline rediscovery) strictly inside `cache\pipelines\pc\` — never touching `bin\render.pack`, `cache\dstorage\`, nested subdirs, or `<game-dir>`.
   - **Best choice after an NVIDIA/AMD GPU driver update** to eliminate stale PSO stutter or driver-mismatch crashes.

### Thread Tuning, Cancellation & Safety Lock
- **`SHADER_THREADS` Slider**: Adjustable from `1` up to your CPU's logical core count, with a 1-click **50% Sweet Spot** pill (`ceil(logical_cpus / 2)`, matching `PLAY.cmd`) to keep Windows responsive during a 5–15 minute clean compile.
- **Live Progress, Parts Counter & Bounded ANSI Log**: Displays stage pill, progress bar, `completed / total parts` badge, live `Elapsed` timer (updates only while actively building — zero idle CPU), bounded 600-line virtualized ANSI log, **Open `cache\` Folder**, **Copy Log**, and red **Cancel Build** button.
- **Game-Running Lock (`423 LOCKED`)**: Rebuilds and PSO clears are blocked while GTA VI is running and acquire the `BuildingShaders` lock state so game launches and config edits stay safely locked until compilation finishes or is cancelled.

---

## 4. Runners Manager (`Runners`)

Runners Manager lets you switch seamlessly between your built-in Hustler installation, other GTA VI PC runner builds on disk, and custom scripts — without cross-contaminating saves, configs, or environment variables.

### Built-In & Shallow Auto-Discovery
- **Built-In Hustler (`Hustler — Current Install`)**: Full `PLAY.cmd` parity, Series X/S lockfile isolation, Graphics Studio/Controls/Mods integration, and Full Vanilla Bypass support.
- **Auto-Discovered Runners**: Click **Rescan Disk** to perform a fast, strictly shallow (depth-1) scan of sibling folders next to your port root and standard `%LOCALAPPDATA%` folders for:
  - **Hustler / CoinTosser** builds (`PLAY.cmd` + `bin\larp.exe`)
  - **VODKA** builds (`vodka.exe` + `.al-release.txt`)
  - **LarpCity / CNF-Larp-Community / VIctory** builds (`larp.exe` / `victory.exe` + `BUILD.txt`)
- **Custom Runners (`.exe`, `.cmd`, `.bat`, `.ps1`)**: Click **Add Custom Runner** and browse to any folder or executable/script to auto-detect kind, default arguments, and capabilities.
  - Discrete 1-argument-per-line editor supporting template variables (`{game_exe}`, `{game_dir}`, `{data_dir}`, `{cache_dir}`, `{console}`, `{runner_root}`).
  - PowerShell `.ps1` scripts execute cleanly via `-NoProfile -ExecutionPolicy Bypass -File` (never `-Command`).
  - Interactive `.cmd`/`.bat` scripts containing `set /p`, `pause`, or `choice` are automatically detected and launched in a visible console window so they never hang.

### Safe Cross-Runner Isolation (`RunnerLocal` vs `Shared`)
- **RunnerLocal (Default for External Runners)**: External runners use `EnvPolicy::MinimalPlusOverrides` (only `LARP_GAME_DIR` + runner-local runtime paths + your explicit `env_overrides`) and keep their own local `data\` / `cache\` folders. Hustler's `LARP_TILE_HEAP_MB`, `LARP_CACHE_DIR`, and `playing` lockfile are **never** leaked into external VODKA or LarpCity builds.
- **Shared (Opt-In)**: Optionally share Hustler's `data\` directory with another runner (a clear compatibility warning is shown because `settings.ini` keys and PSO formats can differ across runners).
- **Inspect SHA-256 & Spec Drawer**: On-demand SHA-256 hashing of the runner executable and companion DLL, full capability badges (`D3D12`, `DLSS`, `Ray Recon`, `Streamline FG`, `DLSS 5 NR`, `FSR`, `XeSS`, `MFG`, `VISE`, `ViceHook`, `TrueKeys`), and exact resolved `ARGV` preview with Copy.

---

## 5. Graphics Studio (`Graphics`)

Graphics Studio manages all **133** `settings.ini` keys per console profile (Series X or Series S), root preset `.txt` files, saved presets, and curated `LARP_*` launch overrides.

### All 6 Studio Tabs
1. **Display & HDR**: Resolution (including 16:10, 21:9, and 32:9 ultrawide support via `larp-ultrawide`), Window Mode, Output Size, V-Sync, Frame-Rate Cap (`auto` VRR formula or fixed FPS), and HDR10 + RenoDX tuning (`hdr`, `hdr_max_nits`, `hdr_paper_white`, `hdr_shadows`, `hdr_highlights`).
2. **Upscaling & DLSS**: DLSS Super Resolution & mode (DLAA Native through Ultra Performance), RCAS/CAS Sharpening, **DLSS SR Preset** (`dlss-preset.txt`) & **RR Preset** (`rr-preset.txt`), **Ray Reconstruction**, **DLSS 5 Neural Rendering** (RTX 50), **Frame Generation** (`2x`/`3x`/`4x`), **Stay Under Screen**, **NVIDIA Reflex**, and **Reflex 2 Frame Warp**.
3. **Camera & Post-FX**: First-Person View & FOV (`60°–120°`), Depth of Field, Vignette, Aim/Speed Vignette, Dark Screen Edges, Heat Haze, Screen Darkening Strength, Lens Flare, Color Temperature, Draw Scale, Crowd & Traffic Density, TAA, Motion Blur, Gamma, and F9 Performance Overlay scale/side.
4. **Textures & Shadows**: Sharper Textures, Texture Detail mip drop, Sun Shadow Sharpness (`100–2000`), and Soft Shadows (`0%–100%`, auto-normalizing legacy `low/medium/high/ultra` values without shadowing).
5. **Engine Quality & RT (`[untested]`)**: All 80 engine quality keys organized into 5 collapsible accordions — *Ray Tracing & BVH* (incl. `bvh_quality = ultra+` 1,400 MiB warning), *Core Engine Quality*, *Shadow Fine-Tuning*, *Streaming, GPU Features & Misc*, and the *15-Key LOD & Texture Distance Matrix*.
6. **Launch Env (`LARP_*`)**: 24 curated launch environment variables across *Memory & Streaming*, *CPU & Threads* (CCD pinning, large pages), *Display & Overlays* (`LARP_ULTRAWIDE`, `LARP_NO_LETTERBOX`, `LARP_NATIVE_PC_CONFIG`), *Graphics & NGX*, plus Stability Guard toggles and the opt-in **Lock `LARP_RR` in Environment** switch.

### F10 Timing Badges & Dependency Guardrails
- Every option displays its in-game F10 apply timing badge: **Live (F10 Now)**, **Renderer Reset**, **Restart Required**, or **Start to Enable** (`ray_reconstruction`).
- **DLSS / RR / FG / Reflex / Frame Warp Rules**:
  - Enabling **Frame Generation** requires DLSS ON, forces **Reflex ≥ On**, and checks `bin\vise.ini` for `frame_gen_compat = off` (offering a 1-click fix to `safe`).
  - **Reflex 2 Frame Warp** cleanly notes that it pauses while DLSS Frame Gen is active unless `LARP_FRAME_WARP_WITH_FG=1`.
  - Missing DLLs (`nvngx_dlss.dll`, `nvngx_dlssd.dll`, `sl.interposer.dll`, `nvngx_dlssnr.dll`, `nvngx_latewarp.dll`) and stale `%TEMP%` crash markers are surfaced inline.
- **Presets & Search**: Use the top search bar, **Modified Only** filter, **Save / Apply / Delete Preset** toolbar, and **Review Diff & Save** modal. Resetting defaults preserves Series S `1920x1080` and leaves your DualSense settings untouched.

---

## 6. Controls & Bindings Lab (`Controls`)

Controls Lab eliminates dual-hook input bugs and gives you a unified editor across TrueKeys, Hustler Built-In KBM, DualSense, and every configurable mod hotkey.

### 3-Way KBM Arbitration Banner
At the top of Controls Lab, a live status banner monitors all three KBM input layers simultaneously:
- **TrueKeys** (`bin\mods\truekeys.dll` + `bin\truekeys.ini`)
- **Hustler Built-In KBM** (`bindings.ini` `Enabled = 1`)
- **VISE MnK** (`bin\plugins\vise-mnk.asi` — kept cleanly in **Standby** when another engine is active)

Use the 1-click **Switch KBM Engine** button (when the game is closed) to switch cleanly between **TrueKeys** and **Hustler Built-In** — the launcher automatically moves `truekeys.dll` ↔ `.disabled\` and flips `bindings.ini` `Enabled = 0 | 1` so two KBM hooks never fight each other.

### TrueKeys Editor: Simple Mode vs. Expert Mode
- **Simple Mode (77 Atomic Bindings)**: Organized by *On Foot*, *Combat & Aim*, *Vehicle*, *Aircraft*, *Menu & Map*, *Mouse & Camera* (16 `[mouse]` keys), and *Behavior & Timing* (20 `[options]` keys). Rebinding complex paired actions (**Focus Mode**, **Weapon Wheel**, **Interact/Loot/Carry**, **Reload/Melee**, **Aim**, **Vehicle Throttle/Brake/Nitro/Horn/Headlights**, **Aircraft Pitch/Roll**) atomically updates all linked sections while protecting synthetic `F13..F23` plumbing.
- **Expert Mode (Full 25-Section AST)**: Direct line-by-line editing of all 25 sections (`[native]`, `[foot]`, `[aim : -]`, `[car : vehicle]`, etc.) with `truekeys-names-1.txt` action autocomplete, additive `[native]` duplicate support, `# >>> generated` boundary guards, and lossless CRLF/comment preservation.
- **Health & Restore**: Displays live `bin\truekeys-status.txt` parse status (`version`, `loads`, `problems`) and 1-click restore to your immutable initial baseline or legacy `backups\truekeys.ini.before-w4.bak`.

### Hustler Built-In (`bindings.ini`), DualSense & Mod Hotkeys
- **Hustler Built-In Tab**: Edit all 15 options and 40 control slots with `F5`–`F10` reserved-key protection and restart-only key badges (`Enabled`, `NativeAim`, `MenuMouse`, `Prompts`).
- **Controller & DualSense Tab**: Configures the 4 `ds_*` keys in `settings.ini` (`ds_speed_limiter`, `ds_haptics_gain`, `ds_speaker`, `ds_police_radio`) plus 16 `LARP_*` input environment variables (adaptive triggers, lightbar color picker `#RRGGBB` or named colors, Bluetooth polling/buffer, touchpad mode, prompt icons).
- **Mod Hotkeys & Conflict Matrix Tab**:
  - Editable cards for **ViceHook** (`ViceHook.ini`, auto-formatted as decimal VKs), **Driving Overhaul** (`DrivingOverhaul.ini` 4 VKs + 5 pad indices), **Kerosene Trainer** (`Kerosene\settings.ini` 14 hotkeys, 15 pad combos, `pad_combo_window`, and `keybind.N` macro builder), **Wardrobe Studio** (`WardrobeStudio.ini` `[Shop]` flags), **No Filter** (`nofilter.luau` `compare_key`), and **VISE** (`hide_cursor`).
  - **Read-Only Reserved & Hardcoded Hotkeys** reference (`F7`, `F8`, `F9`, `F10`, `F11`, `Alt+Enter`, `AutoIndicators`, `ImmersiveLights`, `Better ATMs`, `Homestead`, `BHM`).
  - **Context-Aware Conflict Matrix**: Flags `error` (dual-KBM, global mod collisions, reserved engine keys), `warning` (same-section duplicates, `RB+Right` ViceMenu pad collision), and `info` (intentional layer overrides like `[aim]` over `[foot]`).

### Zero-Global-Hook Key Capture Modal & Opt-In Live-Reload
- Click any keycap to open the **Key Capture Modal** (`single_key`, `chord`, `vk_only`, `pad_single`, `pad_combo`).
- Captures Mouse4/Mouse5, sided modifiers (`LShift`/`RShift`, `LCtrl`/`RCtrl`, `LAlt`/`RAlt`), `PrintScreen`, `ScrollLock`, `CapsLock`, `Numpad*`, and connected XInput gamepad buttons/combos — with live 4-dialect conflict preview before you click **Apply**.
- **Opt-In Live-Reload Controls**: While GTA VI is running, edits stay locked by default. You can explicitly toggle **Unlock Live-Reload** to hot-reload `truekeys.ini` (when TrueKeys loaded at boot), hot-reloadable slots in `bindings.ini` (when Hustler KBM was active at boot), or `nofilter.luau` (when `enable_luau_watch = true`), while restart-only keys remain safely locked.

---

## 7. Mod Manager & Installer (`Mods`)

Mod Manager discovers, groups, installs, toggles, configures, and monitors every layer of the GTA6HUST / VISE mod ecosystem.

### Drag-and-Drop & Picker Installer
Drag and drop any `.vmod`, `.zip`, `.7z`, loose `.dll`/`.asi`/`.luau`/`.dgtex`/streaming file, or folder directly onto the launcher window (or click **Install Mod**):
1. **Isolated Staging**: Archives extract into `.launcher\staging\<tx_id>\` — **zero writes touch `bin\` until you confirm**.
2. **PE64 Auto-Classification**: Automatically inspects `.asi`/`.dll` exports and imports (`vise_plugin_init`, `shvi_plugin_load`, `ViceHook.dll`) to route VISE plugins to `bin\plugins\` and native DLLs to `bin\mods\`, prompting you clearly for ambiguous `.asi` binaries.
3. **Collision & Inactive-Loader Preview**: Highlights exact SHA-256 collisions (with **Abort**, **Update & Snapshot**, or **Backup & Overwrite** resolution), blocks protected VISE/port core binaries, and warns if a streaming (`mods\stream\`) or texture (`mods\textures\`) mod requires enabling `vise-vfs.asi` or `vise-textures.asi` (with a 1-click auto-enable checkbox).
4. **Atomic Commit & 1-Click Rollback**: Snapshots every overwritten file to `.launcher\snapshots\<tx_id>\`. Use the **Rollback History** button at any time to undo an install or update cleanly.

### Non-Destructive Toggling, Health Badges & Config Editor
- **Layer Filters & Multi-Layer Bundles**: Filter by *All*, *Bundles*, *Hustler Native*, *VISE Plugins*, *Luau Scripts* (showing live `active / max_scripts` usage), *Packages*, *Disabled*, or *Warnings & Updates*.
- **Safe Toggling**: Moves top-level entries to `.disabled\` and moves recursive `mods\stream\` / `mods\textures\` files to `.launcher\disabled-staging\<mod_id>\`. Warns on reverse dependencies and prompts to re-enable `bindings.ini` if you disable TrueKeys.
- **External `<game>` Protection**: Bundles like *Wardrobe Studio* can have their `bin\` plugins toggled safely, while full uninstall is blocked with clear instructions pointing to `ws-setup` so `<game-dir>` is never half-uninstalled.
- **Live Runtime Health Badges**: Parses `logs\play.log`, NUL-sanitized `bin\vise.log`, `bin\truekeys-status.txt`, and per-mod logs to display **Loaded**, **Standby**, **Warning**, **Failed**, **Update Available**, and severe **perf hitch** badges.
- **Per-Mod Config Editor**: Click **Configure** on any mod to edit structured fields, raw text, or pending diffs across 17+ recognized config files (with strict `423 LOCKED` live-reload guardrails).
- **VISE Core Integrity Doctor**: Click **VISE Integrity** for a read-only SHA-256 audit of all 156 files in `bin\.vise-install-manifest.json`, distinguishing `OK`, `Disabled`, `Preserved User File`, `Unexpected Modification`, and `Missing`.

---

## 8. Diagnostics, Backups & Setup (`Diagnostics`)

### Tab 1: Live & Historical Log Inspector
- Inspects `play.log`, `play-before.log`, NUL-sanitized `vise.log` (showing exact count of stripped `\x00` bytes), `crashes.log` (Series X & S), `render.pack.log`, `truekeys-status.txt`, and discovered per-mod logs (`bin\`, `bin\mods\`, `bin\plugins\`).
- Features ANSI color rendering, severity filters (*All*, *Warnings & Errors*, *Errors Only*, *Perf Hitches*), text search, **Follow Tail** live streaming, and **Export Diagnostic Bundle** (creates `.launcher\diag-bundle-<timestamp>.zip` containing `preflight.json`, sanitized logs, and key configs — zero game binaries or saves).

### Tab 2: Backup Vault
- Browse all **Automatic** (rolling 50 pre-write snapshots), **Manual** (pinned checkpoints), **Mod Snapshot** (rollback bundles), **Baseline** (immutable first-edit copies), and **Legacy** (`backups\truekeys.ini.before-w4.bak`, read-only) entries.
- Click **Create Manual Checkpoint** before big experiments, preview line-by-line **Unified Diffs** against live files, and click **Restore** (which automatically takes a pre-restore backup first!).

### Tab 3: Setup, Repair & Cache
- Update and validate `game-dir.txt` via native folder picker.
- Launch the **License-Confirmed Setup / Repair Wizard** (`shadermaker fetch direct3d nvidia`, `hustler pc-program`, `shadermaker make`) with Microsoft and NVIDIA publisher license checkboxes.
- Open **Shader Rebuild Studio**, inspect cache sizes (`cache\pipelines\` vs `cache\dstorage\`), and clear stale `%TEMP%` NGX crash markers.

---

## 9. Safety Locks, Dirty-Close Guard & Troubleshooting

- **Game-Running Safety Lock**: Whenever GTA VI (whether launched from this launcher or externally via `PLAY.cmd`) or `shadermaker.exe` is active, a gold banner appears and file-mutating operations are locked (`423 LOCKED`). Only explicitly unlocked live-reload control/mod edits are permitted.
- **Unsaved Changes Guard**: If you have unapplied edits in Graphics Studio or Controls Lab and try to launch the game or close the launcher, the **Review Pending Changes** dialog lets you inspect all diffs and choose **Save All**, **Discard**, or **Cancel**.
- **Interrupted Full Vanilla Recovery**: If your system loses power during a Full Vanilla launch, simply reopen GTA6HUST Launcher — `bin\xinput1_4.dll` is restored automatically on startup and confirmed via a toast notification.
- **Further Technical Reference**:
  - File formats, INI precedence rules, and `.vmod` specs: [CONFIG_AND_MOD_FORMATS.md](CONFIG_AND_MOD_FORMATS.md)
  - System architecture and runtime soak benchmarks: [ARCHITECTURE.md](ARCHITECTURE.md)
  - Internal command & event API: [IPC_API.md](IPC_API.md)
