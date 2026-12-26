# GTA6HUST Launcher — User Guide (`v1.2.0`)

Welcome to **GTA6HUST Launcher `v1.2.0`**, a standalone, pure-native Rust GPU desktop launcher, configuration studio, multi-runner manager, shader rebuild utility, 6-layer mod manager, save vault, PortWatch VI live tracker, and accessibility-ready companion for the **GTA6HUST (Hustler)** PC port on **Windows 10/11 x64** and **Linux x86_64 (X11 & Wayland)**.

> **Zero Game Files Notice:** GTA6HUST Launcher never modifies, moves, or deletes anything inside your GTA VI game copy (`game-dir.txt`). All configuration edits happen strictly inside your port directory (or portable `.launcher\` / `.launcher/` state folder) with automatic timestamped backups before every write.

---

## Table of Contents

1. [Installation & First Launch (Windows & Linux)](#1-installation--first-launch-windows--linux)
2. [Launch Hub (`Home`) & Multi-Monitor Swap](#2-launch-hub-home--multi-monitor-swap)
3. [Shader Rebuild Studio](#3-shader-rebuild-studio)
4. [Runners Manager & Secure Runner Downloader (`Runners`)](#4-runners-manager--secure-runner-downloader-runners)
5. [Graphics Studio, Hardware Presets & Ultrawide / HUD Studio (`Graphics`)](#5-graphics-studio-hardware-presets--ultrawide--hud-studio-graphics)
6. [Controls & Bindings Lab (`Controls`)](#6-controls--bindings-lab-controls)
7. [Mod Manager, Online Updates & How-to-Use Guides (`Mods`)](#7-mod-manager-online-updates--how-to-use-guides-mods)
8. [Saves Manager & Custom Folder Routing (`Saves`)](#8-saves-manager--custom-folder-routing-saves)
9. [PortWatch VI Live Tracker (`PortWatch VI`)](#9-portwatch-vi-live-tracker-portwatch-vi)
10. [Diagnostics, Backups & Setup (`Diagnostics`)](#10-diagnostics-backups--setup-diagnostics)
11. [Settings Menu & Accessibility Suite (`Settings`)](#11-settings-menu--accessibility-suite-settings)
12. [Safety Locks, Dirty-Close Guard & Troubleshooting](#12-safety-locks-dirty-close-guard--troubleshooting)

---

## 1. Installation & First Launch (Windows & Linux)

### Windows 10/11 x64 — Three Ways to Install
Download the latest release from [GitHub Releases](https://github.com/Jhill1203/GTA6HUST-Launcher/releases) (all options are **100% per-user, zero-UAC, zero WebView2, and zero Node.js**):

1. **Per-User Windows Setup Wizard (`GTA6HUST-Launcher-1.2.0-Setup.exe`)** *(Recommended)*
   - Pure-native Vice-Noir GPU wizard installing into `%LOCALAPPDATA%\Programs\GTA6HUST-Launcher` (or any custom folder), creating Start Menu & Desktop shortcuts, and registering cleanly in *Windows Settings → Installed Apps* for 1-click uninstall.
   - Supports unattended automation: `--silent` / `/S`, `--install-dir <path>` / `/D=<path>`, and `--uninstall`.
2. **Per-User Windows Installer (`GTA6HUST-Launcher-1.2.0-x64.msi`)**
   - Enterprise-friendly WiX v4 per-user MSI (`InstallScope="perUser"`, zero admin elevation required) with `msiexec /i GTA6HUST-Launcher-1.2.0-x64.msi /qn` quiet install support.
3. **Portable Standalone Executable (`GTA6HUST-Launcher.exe`)**
   - Drop directly into your GTA6HUST port root beside `PLAY.cmd` (for example, `H:\GTA6HUST\GTA6HUST-Launcher.exe`) and double-click, or launch from any folder with `--root <path-to-port>`.

### Native Linux x86_64 (X11 & Wayland)
1. Download `GTA6HUST-Launcher-1.2.0-linux-x86_64.tar.gz` (or build from source — see [DEVELOPMENT.md](DEVELOPMENT.md)).
2. Extract `GTA6HUST-Launcher`, make it executable (`chmod +x GTA6HUST-Launcher`), and run it with `--root /path/to/GTA6HUST` (or place it inside your port folder).
3. Supports **both** native Linux runner binaries (`bin/larp`, `.sh` scripts) and Windows `.exe` runners via automatic **`umu-run` → Steam Proton → `wine64` / `wine`** detection (with an isolated `.launcher/wineprefix` managed automatically).

### First-Time Port Setup & Persistent Navigation Sidebar
- If `game-dir.txt`, `bin\D3D12\D3D12Core.dll`, `bin\larp.exe`, or `bin\render.pack` are missing, the **Preflight Health Strip** highlights what is needed and lets you launch the built-in **Setup / Repair Wizard** or use **Settings → Game Paths & Finder** to locate your legal game copy automatically (after explicit permission confirmation).
- **Persistent Left Rail (9 Views)**:
  - **GTA VI Identity Card**: Displays your local `xbs_logo_480.png` thumbnail (read-only from `game-dir.txt`), Hustler Release number, and installed VISE version.
  - **Console Tier & Active Runner Pill**: Shows **Series X** or **Series S** alongside your active runner with a 1-click **Switch** shortcut.
  - **Quick Swap Window Strip (`Swap Win`)**: On multi-monitor setups, moves the launcher window cleanly to the next display in one click.
  - **Live Badges**: Unsaved draft dots (`●`), Graphics modified count, Control conflict count, Mod warning count, Saves junction warning, **PortWatch VI unread update count**, and Diagnostics alert count stay visible at a glance.
  - **Pinned Bottom Dock**: Quick **PLAY GTA VI** button and collapsible **Live Console** toggle available from every view.

---

## 2. Launch Hub (`Home`) & Multi-Monitor Swap

The Launch Hub gives you immediate visibility into port readiness, save isolation, target display selection, quick graphics presets, Ultimate Edition entitlements, launch modes, and real-time launch output.

### Series X vs. Series S Save & Config Isolation
- **Xbox Series X (`data\7952987A\`)**: Full target profile with isolated `settings.ini` and `saves\`.
- **Xbox Series S (`data-series-s\7952987A\`)**: Lower-spec profile with its own isolated `settings.ini` (automatically bootstrapped with `resolution = 1920x1080` on first edit or launch) and `saves\`.
- **Atomic First-Run Save Copy**: When launching a profile whose `saves\` folder is empty while the other profile has saves, the launcher performs an atomic `saves.new → saves` copy matching `PLAY.cmd`, leaving your original saves untouched.
- **Cross-Console Playing Lock**: Built-in Hustler launches hold the opposite profile's `playing` lock (`FILE_FLAG_DELETE_ON_CLOSE` on Windows / `flock(LOCK_EX | LOCK_NB)` on Linux) so two console profiles cannot corrupt shared caches simultaneously.

### Target Display Selection & Live Monitor Swapping
Hustler does not expose a native `LARP_MONITOR` environment variable; instead, it creates its initial window on the primary display and natively handles `WM_WINDOWPOSCHANGED` to re-snap borderless windows and sync `frame_rate = auto` to the destination display's refresh rate.
- **Target Display Picker (Launch Hub & Graphics Studio)**: Choose **Primary / Auto** or any specific attached monitor (e.g. `\\.\DISPLAY2 — 3440×1440 @ 165 Hz`). When you click **PLAY GTA VI**, a bounded 30-second watcher automatically snaps the game window onto your chosen monitor with Per-Monitor-V2 DPI re-check and exits immediately once settled (zero idle CPU).
- **1-Click Swap Monitor (Pre-Launch & Live In-Game)**: Click **Swap Monitor** on the Launch Hub (or **Move Live Game Window** inside *Graphics Studio → Display & HDR*) to cycle the game cleanly onto the next monitor — even **while GTA VI is already running**!
- **Interactive Monitor Topology Canvas**: Open *Graphics Studio → Display & HDR* to inspect a GPU-painted spatial map of all attached monitors, click any display to assign it as your game target, or move the launcher window itself.

### Launch Modes & Zero-Mutation Safe Mode KBM
Select your launch mode directly from the Launch Command Deck beside **PLAY GRAND THEFT AUTO VI**:

| Launch Mode | What It Does | When to Use It |
|---|---|---|
| **Standard Launch** | Full `PLAY.cmd` parity launch with all active Hustler native mods (`bin\mods\`) and VISE plugins/scripts (`bin\xinput1_4.dll`). | Everyday gameplay. |
| **No Hustler Native Mods (`LARP_NO_MODS=1`)** | Sets `LARP_NO_MODS=1` so `larp.exe` skips `bin\mods\*.dll`/`.asi` (including TrueKeys), while VISE plugins/scripts stay active. | Diagnosing crashes caused by native Hustler DLLs. |
| **Full Vanilla Bypass** *(built-in Hustler only)* | Sets `LARP_NO_MODS=1` **and** temporarily renames `bin\xinput1_4.dll` → `bin\xinput1_4.dll.off` for the duration of the session. Writes `.launcher\crash-recovery.json` **before** renaming so VISE restores automatically on exit — or on next launcher startup if the PC/game crashes. | Testing 100% unmodded baseline stability. |

**Zero-Mutation Safe Mode KBM**: When launching **No Hustler Native Mods** or **Full Vanilla Bypass** while `bindings.ini` has `Enabled = 0` (the normal TrueKeys setup), the confirmation dialog offers **Enable temporary Hustler Built-In KBM (zero-mutation)**. When enabled, the launcher passes `LARP_MNK_BINDINGS=.launcher\safe-bindings.ini` so you keep full keyboard/mouse control in Safe Mode without ever editing your real `bindings.ini`.

### Quick Graphics Preset Strip, Entitlements & Preflight Health
- **Quick Graphics Preset Strip**: Switch between **Series S**, **Series X**, **PS5**, **PS5 Pro**, or your saved **Custom** graphics presets directly from the Hub.
- **Ultimate Edition Entitlements Toggle (`LARP_OWNED`)**: Quickly switch between **Ultimate Edition** (`9PN4LLBR8RCH,9PLVSSH8849X`, matching `PLAY.cmd`) and **Standard Edition** (omits `LARP_OWNED`), with per-pack checkboxes and custom store IDs available under *Graphics Studio → Launch Env*.
- **6-Chip Preflight Health Strip**: Read-only verification of **Game Copy** (`game-dir.txt`), **Port Build** (`bin\made.txt` vs `PLAY.cmd`), **Shader Pack** (`bin\render.pack`), **Runtimes** (Agility SDK `1.621.0` SHA-256 + 10 core NVIDIA DLLs + optional RTX 50 DLLs + VC++), **KBM Engine**, and **Mods & VISE**.
- **Automatic Alert Banners with 1-Click Fixes**:
  - **VISE Frame Gen Conflict**: Patches `bin\vise.ini` `frame_gen_compat = safe` in one click whenever DLSS Frame Generation is enabled while `frame_gen_compat = off`.
  - **Stale `%TEMP%` NGX Crash Markers**: Detects `hustler_dlssnr_ngxf18.marker` (DLSS 5 Neural Rendering) and `hustler_framewarp_ngxf15.marker` (Reflex 2 Frame Warp) with a 1-click **Clear Marker** button.
- **Live ANSI Console Drawer**: Collapsible bottom drawer streaming live ANSI-colored `logs\play.log` output (with Colorblind daltonization when enabled in Accessibility) plus live filtering, **Follow** tail toggle, **Copy**, and **Clear**.

---

## 3. Shader Rebuild Studio

Open **Shader Rebuild Studio** from any of three entry points:
- **Launch Hub (`Home`)**: Click the **`SHADER PACK`** preflight chip or **Rebuild Shaders** in *Snapshots & Maintenance*.
- **Graphics Studio (`Graphics`)**: Click **Rebuild Shaders** in the top header toolbar.
- **Diagnostics & Backups (`Diagnostics`)**: Open *Setup, Repair & Cache* and click **Rebuild Shaders & PSO Cache**.

### Live Telemetry Cards
Displays a read-only 2×2 snapshot before mutating anything:
- **Shader Pack (`bin\render.pack`)**: Compiled size, last updated UTC timestamp, shader pair count and GPU vendor tag (`NVIDIA`, `AMD`, `Intel`) parsed from `bin\render.pack.txt`, and `.bak` backup state.
- **Source & Compiler (Read-Only)**: `<game-dir>\shaders.rpf` size, `bin\shadermaker.exe` status, and any queued resumable parts in `bin\render.making\` or `<KEEP>\cache\`.
- **PSO Pipeline Cache (`cache\pipelines\pc\`)**: Total cache size, clearable `pipelines.bin` & `ready-*.bin` counts/bytes, and `collected*.txt` pipeline lists.
- **DirectStorage Cache (`cache\dstorage\`)**: Asset streaming cache size, marked **Protected** (never deleted by shader rebuilds or PSO clears).

### Three Operation Modes
1. **Incremental / Resume**: Runs `shadermaker.exe make "<GAME>" "bin\render.pack" --cache "<KEEP>\cache" --threads <N>`, resuming partial work and compiling only newly seen shader pairs. Optional checkbox clears PSO cache before resuming.
2. **Clean Full Rebuild**: Clears stale shader parts in `bin\render.making\` and `<KEEP>\cache\` (strictly preserving `cache\dstorage\`, `cache\pipelines\`, and `cache\images\`) and compiles a fresh `bin\render.pack`.
   - **Backup & Auto-Restore Protection** *(Recommended, enabled by default)*: Renames working `bin\render.pack` → `bin\render.pack.bak` (and `render.pack.txt` → `.bak`) before compiling. Cancelling via **Cancel Build** (`TerminateJobObject` on Windows / `kill(-pgid)` on Linux) or encountering an error restores your previous `render.pack` automatically.
3. **Clear PSO Cache Only**: Instantly deletes top-level `pipelines.bin` & `ready-*.bin` (and optionally `collected*.txt`) strictly inside `cache\pipelines\pc\` — **best choice after an NVIDIA/AMD GPU driver update** to eliminate stale PSO stutter.

- **`SHADER_THREADS` Slider**: Adjustable from `1` up to your CPU's logical core count, with a 1-click **50% Sweet Spot** pill (`ceil(logical_cpus / 2)`, matching `PLAY.cmd`).
- **Game-Running Lock (`423 LOCKED`)**: Blocked while GTA VI is running and acquires the `BuildingShaders` lock state until finished or cancelled.

---

## 4. Runners Manager & Secure Runner Downloader (`Runners`)

Runners Manager lets you discover, download, inspect, and switch between multiple GTA VI PC runner builds without cross-contaminating saves, configs, or environment variables.

### Built-In, Auto-Discovered & Custom Runners
- **Built-In Hustler (`Hustler — Current Install`)**: Full `PLAY.cmd` parity, Series X/S lockfile isolation, Graphics Studio/Controls/Mods integration, and Full Vanilla Bypass support.
- **Shallow Auto-Discovery (`Rescan Disk`)**: Fast depth-1 scan of sibling folders next to your port root and standard `%LOCALAPPDATA%` / Linux user folders for **Hustler / CoinTosser**, **VODKA** (`vodka.exe` + `.al-release.txt`), and **LarpCity / CNF-Larp-Community / VIctory** (`larp.exe` / `victory.exe` + `BUILD.txt`).
- **Custom Runners (`.exe`, `.cmd`, `.bat`, `.ps1`, `.sh`, or Linux ELF)**: Discrete 1-argument-per-line editor supporting template variables (`{game_exe}`, `{game_dir}`, `{data_dir}`, `{cache_dir}`, `{console}`, `{runner_root}`). PowerShell `.ps1` scripts execute cleanly via `-NoProfile -ExecutionPolicy Bypass -File`, and interactive `.cmd`/`.bat` scripts launch in a visible console window so they never hang.
- **Safe Cross-Runner Isolation (`RunnerLocal` vs `Shared`)**: External runners default to `RunnerLocal` + `EnvPolicy::MinimalPlusOverrides` (passing only `LARP_GAME_DIR`, runner-local runtime DLL paths, and your explicit `env_overrides`). Opting into `Shared` displays a compatibility warning before sharing `data\`.
- **Inspect SHA-256 & Spec Drawer**: Computes on-demand SHA-256 hashes, displays capability badges (`D3D12`, `DLSS`, `Ray Recon`, `Streamline FG`, `DLSS 5 NR`, `FSR`, `XeSS`, `MFG`, `VISE`, `ViceHook`, `TrueKeys`), and previews exact resolved `ARGV`.

### Secure System-Aware Runner Downloader (`Download Runner`)
Click **Download Runner** in the Runners header to browse and install verified PC runners directly into `.launcher\runners\` (automatically registered as isolated `RunnerLocal` profiles):
- **8 Verified Upstream Repositories**: `larp-more-better` (Hustler), `vodka` (`git.gtahub.st`), `Suspect`, `tequila`, `vcrr`, `yotikz`, `clancy-larp`, and `kelvaroq`, plus a **Custom HTTPS URL** mode supporting GitHub Releases, Gitea/Forgejo Releases, or direct `.zip`/`.7z` archives.
- **System-Aware Parallel Threading (`1..=8`)**: Automatically inspects your CPU cores and available RAM to scale parallel HTTP `Range` downloads (`Auto` recommended, with manual `1..=8` override slider).
- **Defense-in-Depth Verification**: Strict HTTPS TLS 1.2/1.3, SSL certificate revocation checks, SSRF private-IP blocking on every redirect hop, streaming SHA-256 verification against upstream `SHA256SUMS.txt`/`.sha256` sidecars (fail-closed — deletes partial downloads on mismatch), zip-slip/zip-bomb/symlink protection (1 GiB / 4,096 files max), and instant **Cancel** cleanup.

---

## 5. Graphics Studio, Hardware Presets & Ultrawide / HUD Studio (`Graphics`)

Graphics Studio manages all **138** `settings.ini` keys per console profile (**58** `[picture]` + **80** `[untested]` = **131** active Graphics Studio keys + 4 DualSense + 3 preserved `idle`), root preset `.txt` files, hardware & custom presets, Ultimate Edition entitlements, and curated `LARP_*` launch overrides.

### 5-Way Hardware & Custom Preset Bar
Directly at the top of Graphics Studio (and mirrored on the Launch Hub), choose between **4 immutable built-in console presets** plus your own **Custom** saved presets:
- **Series S (`builtin:series_s`)**: Crisp 1080p Series S baseline tuned for lighter GPUs.
- **Series X (`builtin:series_x`)**: Authentic Series X high-fidelity baseline.
- **PS5 (`builtin:ps5`)**: Balanced PlayStation 5 visual profile with DualSense `ds_*` haptics/speaker defaults and optional PlayStation prompt/DualSense `LARP_*` environment flags.
- **PS5 Pro (`builtin:ps5_pro`)**: Enhanced PlayStation 5 Pro fidelity & ray-tracing profile with optional DualSense `LARP_*` flags.
- **Custom Presets**: Save, apply, or delete your own named presets (built-in presets are read-only and auto-detected whenever your current `settings.ini` matches one).

### `Default (<Effective Value>)` Option Labels
Every dropdown across all 6 Graphics Studio tabs now resolves `"default"` into its exact effective engine value — for example, **`Default (3840x2160)`** on Series X vs **`Default (1920x1080)`** on Series S, or DLSS-DLL-aware upscaler defaults — while still writing clean `"default"` back to `settings.ini` so your file stays minimal and forward-compatible.

### All 6 Graphics Studio Tabs

1. **Display & HDR**:
   - **Interactive Monitor Topology Map**: Click any connected display to set your launch target monitor, or move a running game / launcher window across screens.
   - **Ultrawide, Aspect Ratio & Framing Card**:
     - Aspect-grouped resolution selector (**16:9**, **16:10**, **21:9 Ultrawide**, **32:9 Super-UW**, **Custom Aspect**), inline custom **`W × H`** input, and 1-click **Match Monitor** button.
     - Quick toggles for **`LARP_ULTRAWIDE`** and **`LARP_NO_LETTERBOX`**, plus **`loading_art`** (`fit` vs `fill` / `LARP_LOADING_ART`) so loading screens either fit cleanly or fill ultrawide panels edge-to-edge.
     - Automatic conflict alert banner if legacy ultrawide DLLs (`bin\dxgi.dll`, `bin\mods\dxgi.dll`, `bin\mods\HUD169.dll`, `bin\mods\ViceWide.dll`) are active alongside Hustler's native ultrawide support.
   - **In-Game HUD, Safezone & FOV Adjustment Card** *(Hustler Native Tier 2 Runtime)*:
     - **In-Game HUD Scale (`hud_scale`, `0.80–2.00`)**: Scales GTA VI's native HUD/UI plane cleanly (with automatic UI backbuffer budget expansion below `1.0`).
     - **Display Safe Zone Floor (`safezone_min_x` / `safezone_min_y`, `0.10–0.93`)**: Lowers the in-game Display Safe Zone slider floor from stock `0.93` down to `0.10` with a **live GPU-painted Safezone Preview Bar** and 1-click aspect presets: **Edge-Anchored (`0.93`)**, **21:9 Centered (`0.75`)**, and **32:9 16:9-Centered (`0.50`)**.
     - **Camera FOV Scale (`fov_scale`, `0.50–2.00`)**: Global camera field-of-view multiplier across gameplay cameras.
     - Clearly separated **Hustler F9 Perf Overlay *(Not GTA HUD)*** and **Edge-Cleanup Post-FX** strips so users never confuse Hustler's debug panel with GTA VI's native HUD.
   - Standard **Window Mode**, **Output Size**, **V-Sync**, **Frame-Rate Cap**, and **HDR10 + RenoDX** controls (`hdr`, `hdr_max_nits`, `hdr_paper_white`, `hdr_shadows`, `hdr_highlights`).
2. **Upscaling & DLSS**: DLSS Super Resolution & mode (DLAA Native through Ultra Performance), RCAS/CAS Sharpening, **DLSS SR Preset** (`dlss-preset.txt`) & **RR Preset** (`rr-preset.txt`), **Ray Reconstruction**, **DLSS 5 Neural Rendering** (RTX 50), **Frame Generation** (`2x`/`3x`/`4x`), **Stay Under Screen**, **NVIDIA Reflex**, and **Reflex 2 Frame Warp**.
3. **Camera & Post-FX**: First-Person View & FOV (`60°–120°`), Depth of Field, Vignette, Aim/Speed Vignette, Dark Screen Edges, Heat Haze, Screen Darkening Strength, Lens Flare, Color Temperature, Draw Scale, Crowd & Traffic Density, TAA, Motion Blur, Gamma, and F9 Performance Overlay scale/side.
4. **Textures & Shadows**: Sharper Textures, Texture Detail mip drop, Sun Shadow Sharpness (`100–2000`), and Soft Shadows (`0%–100%`, auto-normalizing legacy `low/medium/high/ultra` values without shadowing).
5. **Engine Quality & RT (`[untested]`) — 10 Thematic Sections (80/80 Keys)**:
   - Reorganized into **10 intuitive collapsible sections** with a top **Section Quick-Filter Pill Bar** and **Expand All / Collapse All** controls:
     1. *Ray Tracing & Reflections* (8 keys, incl. `bvh_quality = ultra+` 1,400 MiB warning)
     2. *Lighting & Atmospherics* (8 keys)
     3. *Shadows & Occlusion* (9 keys)
     4. *Water & Reflections* (8 keys)
     5. *Characters, Hair & Fur* (6 keys)
     6. *Vehicles, Weapons & Props* (6 keys)
     7. *Foliage, Terrain & Geometry* (7 keys)
     8. *Textures & Streaming* (5 keys)
     9. *LOD & Texture Distance Scales* (15 keys: 2 World/Grass + 13 Mip/SLOD scales)
     10. *GPU Pipeline & Legacy Diagnostics* (8 keys: 4 D3D12 + 4 recessed *Legacy No-Reader* keys)
6. **Launch Env (`LARP_*`)**:
   - **Ultimate Edition & Store Entitlements (`LARP_OWNED`) Card**: Master switch, individual pack checkboxes (`9PN4LLBR8RCH`, `9PLVSSH8849X`), and optional custom entitlement IDs.
   - Curated `LARP_*` launch variables across *Memory & Streaming*, *CPU & Threads* (CCD pinning, large pages), *Display & Overlays* (`LARP_ULTRAWIDE`, `LARP_NO_LETTERBOX`, `LARP_HUD_SCALE`, `LARP_SAFEZONE_MIN_X/Y`, `LARP_FOV_SCALE`, `LARP_LOADING_ART`, `LARP_NATIVE_PC_CONFIG`), *Graphics & NGX*, plus Stability Guard toggles and the opt-in **Lock `LARP_RR` in Environment** switch.

### F10 Timing Badges & Dependency Guardrails
- Every option displays its in-game F10 apply timing badge (**Live (F10 Now)**, **Renderer Reset**, **Restart Required**, or **Start to Enable**).
- Enabling **Frame Generation** requires DLSS ON, enforces **Reflex ≥ On**, and checks `bin\vise.ini` for `frame_gen_compat = off`.
- Resetting defaults preserves Series S `1920x1080` and leaves DualSense keys untouched unless explicitly included.

---

## 6. Controls & Bindings Lab (`Controls`)

Controls Lab eliminates dual-hook input bugs and provides a unified editor across TrueKeys, Hustler Built-In KBM, DualSense, and every configurable mod hotkey.

### 3-Way KBM Arbitration Banner
Monitors **TrueKeys** (`bin\mods\truekeys.dll` + `bin\truekeys.ini`), **Hustler Built-In KBM** (`bindings.ini`), and **VISE MnK** (`bin\plugins\vise-mnk.asi` — held cleanly in **Standby** when another engine is active). Click **Switch KBM Engine** when the game is closed to swap atomically without conflicting hooks.

### TrueKeys Editor: Simple Mode vs. Expert Mode
- **Simple Mode (77 Atomic Bindings)**: Organized by *On Foot*, *Combat & Aim*, *Vehicle*, *Aircraft*, *Menu & Map*, *Mouse & Camera* (16 `[mouse]` keys), and *Behavior & Timing* (20 `[options]` keys). Rebinding complex paired actions (**Focus Mode**, **Weapon Wheel**, **Interact/Loot/Carry**, **Reload/Melee**, **Aim**, **Vehicle Throttle/Brake/Nitro/Horn/Headlights**, **Aircraft Pitch/Roll**) atomically updates all linked sections while protecting synthetic `F13..F23` plumbing.
- **Expert Mode (Full 25-Section AST)**: Direct line-by-line editing of all 25 sections with lazy-loaded `truekeys-names-1.txt` action autocomplete, additive `[native]` duplicate support, `# >>> generated` boundary guards, and lossless CRLF/comment preservation.
- **Health & Restore**: Live `bin\truekeys-status.txt` parse status (`version`, `loads`, `problems`) and 1-click restore to immutable baseline or legacy `backups\truekeys.ini.before-w4.bak`.

### Hustler Built-In (`bindings.ini`), DualSense & Mod Hotkeys
- **Hustler Built-In Tab**: All 15 options and 40 control slots with `F5`–`F10` reserved-key protection and restart-only key badges (`Enabled`, `NativeAim`, `MenuMouse`, `Prompts`).
- **Controller & DualSense Tab**: Configures the 4 `ds_*` keys in `settings.ini` plus 16 `LARP_*` input environment variables (adaptive triggers, lightbar color picker `#RRGGBB` or named colors, Bluetooth polling/buffer, touchpad mode, prompt icons).
- **Mod Hotkeys & Conflict Matrix Tab**: Editable cards for **ViceHook**, **Driving Overhaul**, **Kerosene Trainer** (14 hotkeys, 15 pad combos, `keybind.N` macros), **Wardrobe Studio**, **No Filter** (`nofilter.luau`), and **VISE**, alongside a read-only reserved/hardcoded hotkey reference and context-aware conflict matrix (`error` / `warning` / `info`).

### Zero-Global-Hook Key Capture Modal & Opt-In Live-Reload
- Click any keycap to open the **Key Capture Modal** (`single_key`, `chord`, `vk_only`, `pad_single`, `pad_combo`) — captures Mouse4/5, sided modifiers (`LShift`/`RShift`, `LCtrl`/`RCtrl`, `LAlt`/`RAlt`), `PrintScreen`, `F10`, `ScrollLock`, `CapsLock`, `Numpad*`, and on-demand XInput gamepad buttons/combos with live 4-dialect conflict preview.
- **Opt-In Live-Reload Controls**: Toggle **Unlock Live-Reload** while GTA VI is running to hot-reload `truekeys.ini`, hot-reloadable `bindings.ini` slots, or `nofilter.luau` (`enable_luau_watch = true`) while restart-only keys stay safely locked.

---

## 7. Mod Manager, Online Updates & How-to-Use Guides (`Mods`)

Mod Manager discovers, groups, installs, updates, documents, toggles, configures, and monitors every layer of the GTA6HUST / VISE mod ecosystem.

### Toggleable Online Mod Update Checker & 1-Click Update Downloads
- **Explicit Privacy / Offline Gate (`Online Updates: ON / OFF`)**: Toggle online update checking at any time from the Mod Manager header (or *Settings → Updates & Sync*). When switched **OFF**, the launcher makes **ZERO outbound network requests** for mod updates and skips cached update badges cleanly.
- **Built-In Upstream Feeds + Custom Per-Mod Sources**: Includes verified release feeds for **VISE Core**, **Kerosene** (with automatic Forgejo fallback), **Native Quit**, **Homestead**, **Wardrobe Studio**, and **Achievements**, plus per-mod custom source overrides (**GitHub Release**, **Gitea/Forgejo Release**, **JSON Manifest**, or **Disabled**).
- **1-Click Download & Stage**: When an update is available, click **Download Update** to fetch the verified release asset using the system-aware multi-threaded downloader (with live progress bar, SHA-256 verification, and **Cancel**), then hand it straight into the **Mod Install Staging Modal** for safe collision review and atomic commit with rollback snapshot!

### General & Per-Mod "How to Use" Guides
- **How to Use Mods Button**: Opens the built-in 5-section modding manual (*Mod Layers Explained*, *Installing Mods Safely*, *Toggling & Troubleshooting*, *Safe Hotkey Rules*, and a **searchable All-Mods Hotkey Cheatsheet**).
- **Per-Mod "How to Use" Tab**: Every expanded mod card features a dedicated 3rd **How to Use** tab backed by **32+ curated GTA VI mod guides** plus a dynamic extractor that reads bundled `README*`, `.luau` headers, and `.ini` comments/hotkeys for any newly installed community mod.

### Drag-and-Drop Installer, Non-Destructive Toggling & Integrity Doctor
- **Drag-and-Drop Staging**: Drop `.vmod`, `.zip`, `.7z`, loose `.dll`/`.asi`/`.luau`/`.dgtex`/streaming files, or folders directly onto the window. Archives extract into `.launcher\staging\<tx_id>\`, run pure-Rust `pelite` PE64 auto-classification, preview SHA-256 collisions and inactive loaders (`vise-vfs.asi` / `vise-textures.asi`), snapshot overwritten files to `.launcher\snapshots\<tx_id>\`, and support **1-Click Rollback**.
- **Safe Toggling**: Moves top-level mods to `.disabled\` and recursive `mods\stream\` / `mods\textures\` files to `.launcher\disabled-staging\<mod_id>\`. External `<game>` bundles (*Wardrobe Studio*) can be toggled cleanly while uninstall is blocked with `ws-setup` instructions.
- **Per-Mod Config Editor (19+ Files)**: Structured + raw editor now including ultrawide companion configs (`bin\uw-options.ini`, `uw-options.ini`, `bin\mods\HUD169.ini`) alongside `vise.ini`, `ViceHook.ini`, `DrivingOverhaul.ini`, `Kerosene\settings.ini`, `WardrobeStudio.ini`, `nofilter.luau`, and more.
- **VISE Core Integrity Doctor**: Read-only SHA-256 audit of all 156 entries in `bin\.vise-install-manifest.json`.

---

## 8. Saves Manager & Custom Folder Routing (`Saves`)

The dedicated **Saves** view protects your Series X and Series S campaign progress with atomic ZIP backups, binary slot inspection, cross-console transfers, and zero-admin custom folder routing.

### Binary Manifest Slot Inspector
Automatically parses Hustler's binary save `manifest` for both **Series X** and **Series S** to display each slot's type (**Autosave `SARC0015`**, **Story Slots `SARC0000..`**, **Player**, **Profile Settings**), version count, part count, total size, health status, and last-modified timestamp.

### Atomic ZIP Save Vault & Import
- **Create Backup**: Compresses your active console's `saves\` folder into a timestamped `.zip` inside `.launcher\save-backups\` (or your custom backup folder) with embedded `save-backup-meta.json` (`gta6hust.save_backup.v1`, SHA-256 checksum, slot inventory).
- **Restore & Import Any Save ZIP**: Import `.zip` saves in any common layout (`saves/...`, `7952987A/saves/...`, or bare `<user_hex>/...`) with strict 512 MiB / 10,000-file zip-bomb and zip-slip protection. Every restore, import, copy, or folder move **automatically creates a safety backup first** (`pre_restore`, `pre_import`, `pre_copy`, `pre_move`) and swaps directories atomically (`saves.new → saves`).
- **Legacy Archive Discovery**: Automatically surfaces read-only legacy `backups\saves-*` folders and root `save-*.zip` archives so you can restore them without risking accidental deletion.
- **Copy Between Consoles**: Safely clone saves between **Series X ↔ Series S** with automatic pre-copy safety snapshots.

### Custom Active Saves Folder (Non-Admin NTFS Junction / POSIX Symlink)
Want your active saves stored on a secondary SSD or synced cloud folder (e.g. OneDrive, Syncthing, NAS)?
- Pick any custom folder per console tier (`Series X` or `Series S`) — optionally moving existing saves automatically.
- On **Windows**, the launcher creates a **zero-admin NTFS Directory Junction** (`DeviceIoControl` `FSCTL_SET_REPARSE_POINT`) so `larp.exe` and `PLAY.cmd` transparently read/write your custom folder with OneDrive-safe semantics. Resetting back to default removes **only** the junction pointer (`remove_junction_only`) and never deletes files inside your custom folder.
- On **Linux**, uses standard POSIX directory symlinks with identical safety checks (`assert_not_inside_game_dir()`, `.larp-root` protection, and cross-tier overlap prevention).
- All save mutations enforce hard `423 LOCKED` protection while GTA VI is running.

---

## 9. PortWatch VI Live Tracker (`PortWatch VI`)

**PortWatch VI** integrates live progress tracking directly from [`portwatch-vi.xyz`](https://portwatch-vi.xyz/) so you can monitor every community GTA VI PC port, milestone, tester report, and build update without opening a browser.

### Live Race Leaderboard, Telemetry & Local Runner Matching
- Fetches strictly `https://portwatch-vi.xyz/data/{community,tracker,pinned}.json` over HTTPS with HTTP **ETag (`If-None-Match` / `304 Not Modified`)** caching to `.launcher\portwatch-cache.json` — skipping all affiliate/analytics endpoints (`deals.json`, `backend.js`).
- Displays the exact `modeCounts` **Race Leaderboard** (excluding `nukedBuilds`), overall port readiness score, furthest stage reached, tester/report totals, pinned announcements, upstream commits/news, and direct **Radicle / GitHub / Codefloe / GitLab** repository links.
- Automatically **cross-references your local installed runners** (`runners:list`) so you immediately see which ranked PortWatch projects you already have installed.

### Snapshot Diff Engine & 0%-Idle-CPU Background Scheduler
- Tracks every change across snapshots (`new_projects`, `updated_projects`, `new_pinned`, rank/score/FPS/milestone deltas, 100-entry history) and lights up an unread badge on the Left Rail (**Mark Seen** clears it).
- **Background Auto-Refresh Cadence**: Configure in PortWatch VI or *Settings → Updates & Sync* (`Manual Only`, `Every 1 Hour`, `Every 6 Hours`, `Every 12 Hours`, **`Daily`** [default], or `Weekly`), or turn PortWatch **OFF** completely for zero background traffic.
- Uses a `Condvar`-parked scheduler consuming **0.0% idle CPU**, backing off cleanly for 5 minutes if offline, and waking instantaneously on manual **Refresh Now**.

---

## 10. Diagnostics, Backups & Setup (`Diagnostics`)

### Tab 1: Live & Historical Log Inspector
- Inspects `play.log`, `play-before.log`, NUL-sanitized `vise.log` (showing exact count of stripped `\x00` bytes), `crashes.log` (Series X & S), `render.pack.log`, `truekeys-status.txt`, and discovered per-mod logs.
- Features ANSI color rendering (with optional Colorblind daltonization), severity filters (*All*, *Warnings & Errors*, *Errors Only*, *Perf Hitches*), text search, **Follow Tail** live streaming, and **Export Diagnostic Bundle** (`.launcher\diag-bundle-<timestamp>.zip` containing `preflight.json`, sanitized logs, and key configs — zero game binaries or saves).

### Tab 2: Backup Vault
- Browse all **Automatic** (rolling 50 pre-write snapshots), **Manual** (pinned checkpoints), **Mod Snapshot** (rollback bundles), **Baseline** (immutable first-edit copies), and **Legacy** (`backups\truekeys.ini.before-w4.bak`, read-only) entries.
- Create pinned **Manual Checkpoints**, preview line-by-line **Unified Diffs**, and **Restore** atomically (taking a pre-restore backup first).

### Tab 3: Setup, Repair & Cache
- Update and validate `game-dir.txt` via native folder picker.
- Launch the **License-Confirmed Setup / Repair Wizard** (`shadermaker fetch direct3d nvidia`, `hustler pc-program`, `shadermaker make`) with Microsoft and NVIDIA publisher license checkboxes.
- Open **Shader Rebuild Studio**, inspect cache sizes (`cache\pipelines\` vs `cache\dstorage\`), and clear stale `%TEMP%` NGX crash markers.

---

## 11. Settings Menu & Accessibility Suite (`Settings`)

Open **Settings** from the Left Rail to customize appearance, input, Discord, updates, paths, ultrawide ergonomics, and full WCAG accessibility across **5 dedicated tabs**:

### Tab 1: Appearance, Themes & Ultrawide Ergonomics
- **5 Built-In Themes** (applied instantaneously with live Win32 DWM titlebar re-skinning):
  - **GTA VI Vice-Noir** (`vice-noir`, default)
  - **Leonida Sunset Gold** (`leonida-sunset`)
  - **Vice Ocean Cyan** (`vice-ocean`)
  - **Midnight Obsidian** (`midnight-obsidian`)
  - **High-Contrast Tactical** (`high-contrast-tactical`)
- **Custom JSON Themes (`.launcher\themes\*.json`)**: Click **Export Theme Template** to create a starter JSON palette, customize any of the 24 hex color slots, and click **Import Theme File** to validate and activate your custom theme (or delete custom themes at any time).
- **Ultrawide Launcher Layout Mode**: Choose between **Compact Centered (`1600 px` max workspace, default)** for effortless reading on 21:9/32:9 monitors or **Full-Width UW** (automatically expands card grids from 2 → 3 → 4 columns at `≥1650 px` and `≥2300 px`).

### Tab 2: Controller Navigation & Discord Rich Presence
- **Controller UI Navigation** *(Default: OFF = 0.0% idle CPU)*: Navigate the entire launcher with any XInput controller when focused (**D-Pad / Left Stick** navigate, **Right Stick** scroll, **A** activate, **B** back/close modal, **LB / RB** switch routes, **Y** open Live Console). Automatically pauses when the launcher loses focus, while `KeyCaptureModal` is active, or while GTA VI is running.
- **Discord Rich Presence** *(Default: OFF = 0 threads / 0% CPU)*: Pure native IPC over Win32 Named Pipes (`\\.\pipe\discord-ipc-0..9`) or Linux `$XDG_RUNTIME_DIR` Unix sockets (zero external Discord SDKs), displaying live launcher status or active GTA VI gameplay with optional custom Application Client ID.

### Tab 3: Updates & Sync
- **Launcher Build Info & Self-Updater**: Displays exact version (`v1.2.0`), Git commit SHA, UTC build date, and target triple. Toggle **Auto-Check Launcher Updates** (default OFF for strict offline respect) or click **Check Now**. Verified updates download over strict GitHub HTTPS, verify PE64 headers + SHA-256, and atomically self-replace when GTA VI is closed (`423 LOCKED` while running).
- Unified switches for **Online Mod Update Checks (ON/OFF)**, **PortWatch VI Live Tracking (ON/OFF & Cadence)**, and **Parallel Download Threads (`Auto` or `1..=8`)**.

### Tab 4: Game Paths & Permission-Gated Local Drive Auto-Finder
- Inspect and edit `game-dir.txt`, view your active runner executable, or set a validated **Custom Executable Override** (hard-blocks `game_scarlett_master.exe` and paths inside `<game-dir>`).
- **Auto-Find GTA VI Copy**: Clicking **Scan Local Drives** ALWAYS opens an explicit **Permission Confirmation Dialog** listing exact scan roots, depth limit (`<= 3`), time budget (`<= 8 s`), and skipped system folders before reading a single directory (`permission_granted: true` required). On Linux, also checks Steam `libraryfolders.vdf`, Heroic, Lutris, and Bottles prefixes.

### Tab 5: Accessibility Suite *(Safe to Edit Even While GTA VI Is Running)*
Every accessibility adjustment applies instantaneously with zero restart required:
- **5 Colorblind Modes**: `None`, **Protanopia** (Okabe-Ito), **Deuteranopia** (Okabe-Ito), **Tritanopia**, and **Achromatopsia** (stepped BT.709 grayscale) — remapping both the UI palette and ANSI log streams (Viénot/Machado daltonization), complete with a **live side-by-side Original vs. Adapted Palette & ANSI Log Preview** showing live WCAG contrast ratios!
- **Semantic Status Badges**: Prefixes status pills and alerts with clear non-color tags (`[OK]`, `[WARN]`, `[ERR]`, `[LOCK]`, `[LIVE]`).
- **Global UI Zoom (`85%–160%`)**: Smooth slider plus 1-click presets (`90%`, `100%`, `110%`, `125%`, `140%`, `150%`).
- **WCAG 2.1 AAA High-Contrast Boost**: Elevates text/surface contrast to `>= 7.0:1` with crisp borders and darker modal scrims.
- **Strong Focus Rings**: Paints bold `2.5 px` dual-stroke focus rings around keyboard- and controller-focused controls.
- **Reduced Motion**: Eliminates UI transitions and replaces animated spinners with static `Loading...` indicators (zero animation repaints).
- **Relaxed Spacing**: Expands padding, button height, scrollbar width, and toggle switches (`46×26`) for easier targeting.
- **Screen-Reader Support (AccessKit)**: Native Windows UIA and Linux AT-SPI semantics (`Role::Tab`, `Role::Switch`, `Role::Status`, `Role::DisclosureTriangle`, `Role::RadioButton`, `Role::Button`).

---

## 12. Safety Locks, Dirty-Close Guard & Troubleshooting

- **Game-Running Safety Lock**: Whenever GTA VI (launched here or via `PLAY.cmd`) or `shadermaker.exe` is active, a gold banner appears and file-mutating operations lock (`423 LOCKED`). Only **Settings → Accessibility / Themes** (internal launcher prefs) and explicitly unlocked live-reload control/mod configs are permitted.
- **Unsaved Changes Guard**: Attempting to launch or close with unapplied Graphics or Controls edits opens **Review Pending Changes** (**Save All**, **Discard**, or **Cancel**).
- **Interrupted Full Vanilla Recovery**: If your system loses power during Full Vanilla Bypass, simply reopen GTA6HUST Launcher — `bin\xinput1_4.dll` restores automatically on startup.
- **Stock `hustler_game.dll` Safety Backup**: If you installed the native Tier 2 ultrawide runtime (`hustler_game.dll`), your unmodified stock binary is preserved at `bin\.backup\hustler_game.stock.dll` so you can revert at any time.
- **Further Technical Reference**:
  - File formats, INI precedence, custom themes & save/mod specs: [CONFIG_AND_MOD_FORMATS.md](CONFIG_AND_MOD_FORMATS.md)
  - Architecture, Linux port, security & RAM benchmarks: [ARCHITECTURE.md](ARCHITECTURE.md)
  - Complete 14-namespace IPC & push event reference: [IPC_API.md](IPC_API.md)
