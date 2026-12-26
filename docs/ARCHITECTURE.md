# Architecture Overview (`v1.2.0`)

**GTA6HUST Launcher `v1.2.0`** is a **100% pure-native Rust desktop application** targeting **Windows 10/11 x64** *(with initial, incomplete Linux `x86_64-unknown-linux-gnu` scaffolding deferred for a future release)* built on [`eframe`](https://github.com/emilk/egui) `0.38.1` / `egui 0.38.1` (`glow` OpenGL backend + AccessKit), `image 0.25`, `rfd 0.18`, direct Win32 APIs (`windows 0.62` / `windows-sys 0.61`), and early POSIX/Linux compatibility layers (`libc 0.2` + `core::linux_compat`). It ships as a single standalone native binary with **zero WebView2, zero Chromium, zero Electron, and zero JavaScript/Node.js runtime**.

> **Platform Status Note:** **Windows 10/11 x64** is the complete, verified release platform for `v1.2.0`. Linux (`x86_64-unknown-linux-gnu`) support is **incomplete / work-in-progress** — the POSIX abstractions described below reflect in-progress scaffolding that is not yet finalized or shipped as a prebuilt `v1.2.0` binary.

---

## Table of Contents

1. [System Topology (14 IPC Namespaces & 9 Native Views)](#1-system-topology-14-ipc-namespaces--9-native-views)
2. [Event-Driven Async RPC & Zero-Idle Repaint Pipeline](#2-event-driven-async-rpc--zero-idle-repaint-pipeline)
3. [Core Persistence, Lossless Patching & Atomic I/O](#3-core-persistence-lossless-patching--atomic-io)
4. [Hardened HTTPS Transport & System-Aware Multi-Threaded Downloader](#4-hardened-https-transport--system-aware-multi-threaded-downloader)
5. [Race-Free Lock Monitoring, Monitor Snapping & Crash Recovery](#5-race-free-lock-monitoring-monitor-snapping--crash-recovery)
6. [Cross-Platform Native Host (Windows + Linux), Themes & Accessibility Pipeline](#6-cross-platform-native-host-windows--linux-themes--accessibility-pipeline)
7. [Zero-Global-Hook Input Capture, XInput Navigation & Native Discord RPC](#7-zero-global-hook-input-capture-xinput-navigation--native-discord-rpc)
8. [Backend Services & Isolation Boundaries](#8-backend-services--isolation-boundaries)
9. [Memory Optimization Architecture & Verified `v1.2.0` Benchmarks](#9-memory-optimization-architecture--verified-v120-benchmarks)

---

## 1. System Topology (14 IPC Namespaces & 9 Native Views)

```mermaid
flowchart TD
    UI["eframe 0.38.1 / egui 0.38.1 Glow GPU UI Thread (9 Views + AccessKit)"]
    Bridge["RpcClient (4 Worker Threads)"]
    Events["EventEmitter (crossbeam_channel + request_repaint)"]
    Host["Native Host (Win32 DWM / Linux X11+Wayland, HwndKeyCapture, GamepadNav)"]
    Theme["Lock-Free ThemePalette (24 AtomicU32 Slots) + CVD/WCAG A11y Engine"]
    Cover["Async Cover-Art Loader (RGB8 1280x720 + 96x96 Logo, Read-Only)"]
    Dispatch["ipc::dispatch::dispatch (14 Typed Namespaces)"]

    subgraph Core["src/core — Safety, Storage & Network Primitives"]
        Paths["LauncherPaths (assert_not_inside_game_dir + .larp-root)"]
        IniPatch["3-Mode Lossless ini_patch + Luau Table Patcher"]
        ConfigIO["config_io (PathLocks Mutex + MoveFileExW/rename + Auto-Backup)"]
        Locks["LockMonitor (Adaptive 2000ms/500ms + DELETE_ON_CLOSE / flock)"]
        Http["http_client (TLS 1.2/1.3, Revocation, SSRF + Redirect Guard)"]
        Dl["downloader (SystemNetProfile 1..=8 Range Chunks + SHA-256)"]
        Backup["Backup Vault + LauncherPrefs"]
    end

    subgraph Services["src/services — Domain Engines"]
        Launch["launcher (Preflight, PLAY.cmd Parity, Proton/Wine, Setup)"]
        Shaders["shaders (Telemetry, Job/PGID Cancellable Rebuild, PSO Cleaner)"]
        Monitors["monitors (Display Topology, WM_WINDOWPOSCHANGED Snap Watcher)"]
        Graphics["graphics (138-Key Schema, 5-Way Presets, Ultrawide/HUD/FOV)"]
        Controls["controls (TrueKeys AST, bindings.ini, DualSense, Hotkeys, Conflicts)"]
        Mods["mods (6-Layer Discovery, pelite PE64, Online Updates, Guides, Integrity)"]
        Runners["runners (Discovery, 8-Repo Catalog Downloader, EnvPolicy Isolation)"]
        Saves["saves (Binary Manifest Inspector, Atomic ZIP Vault, NTFS Junction)"]
        PortWatch["portwatch (ETag Feed, Diff Engine, 0%-CPU Condvar Scheduler)"]
        Settings["settings + accessibility (Themes, Discord IPC, Updater, Finder, A11y)"]
        Logs["logs (2 MiB Bounded Corpus, 75ms Live Stream, Diag ZIP)"]
    end

    UI -->|"rpc.call(tag, cmd, params)"| Bridge
    UI --> Theme
    Bridge --> Dispatch
    Dispatch --> Services
    Services --> Core
    Services -->|"Push Events"| Events
    Locks -->|"game_state_changed"| Events
    Host -->|"key_captured"| Events
    Events -->|"HostEvent + request_repaint()"| UI
    Bridge -->|"RpcResponseMsg + request_repaint()"| UI
    Cover -->|"CoverArtLoaded + request_repaint()"| UI
```

---

## 2. Event-Driven Async RPC & Zero-Idle Repaint Pipeline

```mermaid
sequenceDiagram
    participant UI as egui UI Thread
    participant RPC as RpcClient (4 Workers)
    participant Svc as Backend Service
    participant IO as Atomic Config I/O / Net
    participant Emit as EventEmitter

    UI->>RPC: call("gfx:apply", "graphics:apply_changes", params)
    Note over UI: UI thread returns immediately (never blocks)
    RPC->>Svc: dispatch("graphics:apply_changes", params, &ctx)
    Svc->>IO: patch_ini_file(FlatWithSectionHints)
    IO-->>Svc: WriteOutcome (sha256, backup_id)
    Svc-->>RPC: Ok(Value)
    RPC->>UI: enqueue RpcResponseMsg + egui_ctx.request_repaint()
    Note over UI: Wakes from idle sleep, drains responses, paints 1 frame

    par Push Events (Download / Shader / PortWatch / Locks / Theme / A11y)
        Svc->>Emit: emit("download_progress" / "portwatch_updated" / "theme_changed" / ...)
        Emit->>UI: send HostEvent + egui_ctx.request_repaint()
    end
```

### Key Properties
- **Zero Blocking on UI Thread**: Every file scan, archive extraction, PE inspection, HTTP download, process spawn, and native dialog (`rfd`) executes on the 4-thread `RpcClient` pool (`rpc-worker-0..3`) or dedicated bounded worker threads.
- **Zero Idle Polling**: `LauncherApp::ui()` **never** calls `ctx.request_repaint()` unconditionally. Repaints happen strictly on OS input events, RPC responses, `EventEmitter` push events, active toast countdowns (`250 ms`), active Shader Rebuild elapsed timer (`500 ms` strictly while building), active Key Capture pad polling (`33 ms`), foreground-only XInput controller nav (strictly when enabled + focused + game idle), or screenshot QA settling.
- **0%-Idle-CPU Background Schedulers**:
  - **PortWatch VI Scheduler (`services::portwatch::scheduler`)**: Parks indefinitely on a `Condvar` when disabled or set to `manual`; waits exact cadence (`1h`/`6h`/`12h`/`daily`/`weekly`) with 5-minute offline backoff and `<1 ms` shutdown wake; disabled automatically in `--screenshot-view` runs.
  - **Discord Rich Presence (`services::settings::discord_rpc`)**: Spawns **0 threads** when `discord_rpc_enabled == false`.

---

## 3. Core Persistence, Lossless Patching & Atomic I/O

### 3.1 Path Isolation (`src/core/paths.rs`)
- `assert_not_inside_game_dir(target)`: Canonicalizes (or normalizes non-existent tails of) both `<game-dir>` and `target`, strips Windows verbatim `\\?\` prefixes, and rejects any write, rename, extraction, or junction target inside `<game-dir>` with `ErrorCode::ExternalGameFiles`.
- `assert_writable_launcher_target(target)`: Confines all mutations strictly inside `<ROOT>` or `<KEEP>` and hard-blocks zero-touch protected paths (`PLAY.cmd`, `source\`, `backups\`, `bin\.backup\`, `bin\plugins\.backup\`, `bin\.vise-install-manifest.json`, `bin\profiles\`).

### 3.2 3-Mode Lossless INI & Luau Patcher (`src/core/ini_patch.rs`)
- Preserves UTF-8 BOM, CRLF/LF endings, trailing newlines, blank lines, `#`/`;` comments (without misinterpreting `#RRGGBB` hex colors), key casing, and preferred separator (` = ` vs `=`).
- **`FlatWithSectionHints`** (`settings.ini`): Matches Hustler's file-wide `rposition` lookup by replacing the last matching key anywhere in the file first, eliminating legacy `[untested]` shadowing (`shadow_soft_shadows`).
- **`SectionScoped`** (`vise.ini`, `ViceHook.ini`, `WardrobeStudio.ini`, etc.): Matches/inserts strictly within `[section]`.
- **`Flat`** (`bindings.ini`, `DrivingOverhaul.ini`, `Kerosene\settings.ini`, `trunk_outfits.txt`).
- **Surgical Luau Patcher (`patch_luau_settings_table`)**: Rewrites target fields inside `local SETTINGS = { ... }` by brace depth, keeping comments and surrounding Luau intact.

### 3.3 Per-Path Mutex & Crash-Safe Atomic Replacement (`src/core/config_io.rs`)
1. **Per-Path Mutex (`PathLocks`)**: Serializes concurrent writers across shared files (`settings.ini`, `ViceHook.ini`, `DrivingOverhaul.ini`).
2. **Lock Enforcement (`WritePolicy`)**: Blocks writes with `ErrorCode::Locked` while the game is running unless `LiveReloadPolicy::RequiresOptIn` + `allow_live_reload == true` or `WritePolicy::internal_state` (Accessibility, Themes, PortWatch cache, prefs).
3. **Compare-Before-Write No-Op** + **Automatic Pre-Write Backup** (pruning unpinned auto-backups past 50).
4. **Atomic Replace**: Writes `<filename>.launcher.tmp.<pid>.<nonce>`, calls `flush()` + `sync_all()`, and replaces atomically via Win32 `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)` on Windows or atomic `rename()` on Linux.

---

## 4. Hardened HTTPS Transport & System-Aware Multi-Threaded Downloader

Introduced in `v1.2.0` (`src/core/http_client.rs` & `src/core/downloader.rs`) and shared by **Runner Downloader**, **Mod Online Updates**, **PortWatch VI**, and **Launcher Self-Updater**:

### Hardened HTTP Transport (`core::http_client`)
- **Native OS Backends**: Direct Win32 **WinHTTP** on Windows; strict `--tlsv1.2` **`curl`** subprocess transport on Linux (`core::linux_compat`). Zero OpenSSL bundling bloat.
- **TLS & Certificate Hygiene**: Enforces TLS 1.2/1.3 (`WINHTTP_OPTION_SECURE_PROTOCOLS`) and enables SSL certificate revocation checks (`WINHTTP_ENABLE_SSL_REVOCATION`).
- **Manual Redirect & SSRF Defense**: Disables automatic redirects and manually follows up to **5 hops**, re-validating every hop syntactically **and** against DNS-resolved IP addresses — blocking HTTP downgrade, non-443 ports, URL credentials, obfuscated IPs, loopback (`127.0.0.0/8`, `::1`), RFC 1918 private subnets, link-local (`169.254.0.0/16`, `fe80::/10`), CGNAT (`100.64.0.0/10`), IPv6 ULA (`fc00::/7`), and IPv4-mapped/6to4/NAT64 IPv6 bypasses, while stripping sensitive headers across origin changes.
- **Strict Per-Feature Host Allowlists**: PortWatch VI fetches strictly `https://portwatch-vi.xyz/data/{community,tracker,pinned}.json` with ETag (`If-None-Match` / `304`); Launcher Self-Updater restricts assets strictly to GitHub Release HTTPS hosts; `mod_online_update_checks == false` hard-gates all mod HTTP calls before socket creation.

### System-Aware Parallel Downloader (`core::downloader`)
- **`SystemNetProfile::detect()`**: Queries `std::thread::available_parallelism()` and real OS available RAM (`GlobalMemoryStatusEx` on Windows; `/proc/meminfo` `MemAvailable` on Linux).
- **`compute_optimal_threads(cpus, avail_ram_mb, file_bytes)`**: Dynamically scales **`1..=8`** threads (never hardcoded; small `< 4 MiB` payloads cap at `1` thread; respects optional `LauncherPrefs.download_threads_override`).
- **Parallel HTTP `Range` Engine**: Probes `HEAD` + `Range: bytes=0-0` (`https_probe_download`), streams chunk ranges concurrently into pre-allocated `.part` files (falling back cleanly to single-stream when servers lack `Accept-Ranges`), verifies streaming **SHA-256** (fail-closed — deletes `.part` on mismatch), supports instant `Arc<AtomicBool>` cancellation, and emits `75 ms` `Condvar`-throttled `download_progress` push events.

---

## 5. Race-Free Lock Monitoring, Monitor Snapping & Crash Recovery

- **Race-Free `probe_playing_lock` & Kernel Locks (`src/core/locks.rs`)**:
  - **Windows**: Probes `playing` with `write(true).share_mode(0)` without `create`/`truncate`; acquires opposite profile lock with `FILE_SHARE_NONE | FILE_FLAG_DELETE_ON_CLOSE`. Zero-alloc `CreateToolhelp32Snapshot` process scan adapts from **2000 ms** (idle) to **500 ms** (active).
  - **Linux**: Uses non-blocking `flock(LOCK_EX | LOCK_NB)` on `playing` locks and `/proc/<pid>/{comm,cmdline}` scanning (`larp.exe`, `larp`, `vodka.exe`, `shadermaker.exe`, etc.).
- **Process Lifecycle Isolation**:
  - Game sessions run in a detached Win32 Job Object *without* `KILL_ON_JOB_CLOSE` (closing the launcher never kills GTA VI).
  - Shader rebuilds run in a Win32 Job Object *with* `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` (Windows) or POSIX process group `setpgid` + `kill(-pgid)` (Linux) so **Cancel Build** cleanly terminates `shadermaker.exe` and restores `render.pack.bak`.
- **Multi-Monitor Launch-Time Snap Watcher (`services::monitors` + `services::launcher::runner`)**:
  - Because Hustler creates windows on `MONITOR_DEFAULTTOPRIMARY` and responds to `WM_WINDOWPOSCHANGED` by snapping borderless windows (`cover(window, SWP_NOACTIVATE)`) and syncing refresh rate (`REFRESH`/`ON_REFRESH`), launching with a non-primary `target_game_monitor` spawns a bounded **30-second (`250 ms` poll)** `"game-monitor-snap"` thread. It ignores child/tool/console windows and Hustler's `10×10` `on_top.rs` helper (`< 200×150`), snaps the main game `HWND` with Per-Monitor-V2 DPI re-check, and exits immediately once settled or on process exit.
- **Full Vanilla Crash Recovery**: `.launcher\crash-recovery.json` is written *before* renaming `bin\xinput1_4.dll` → `.off` and reconciled automatically on next startup.

---

## 6. Cross-Platform Native Host (Windows + Linux), Themes & Accessibility Pipeline

### Windows & Linux Native Host (`src/host/window.rs`, `src/core/linux_compat.rs`)
- **Windows**: Applies Windows 11 DWM caption/text colors (`DWMWA_USE_IMMERSIVE_DARK_MODE`, `DWMWA_CAPTION_COLOR`, `DWMWA_TEXT_COLOR`) dynamically from the active `ThemePalette` (`titlebar_bg` / `titlebar_text`); loads authentic `Segoe UI`, `Segoe UI Semibold`, and `Cascadia Mono` directly from `%SystemRoot%\Fonts` via `FontDefinitions::empty()` (eliminating `~675 KiB` of redundant bundled fonts on Windows); clamps initial window size to DPI-adjusted monitor work area.
- **Linux (`x86_64-unknown-linux-gnu` — Incomplete / WIP)**: Early scaffolding enables `eframe` `x11` + `wayland` + `default_fonts` + `accesskit_unix`, display probing via `xrandr`/`wlr-randr`/`/sys/class/drm`, `statvfs`, `xdg-open`, and `umu-run`/Proton/`wine` command construction; end-to-end Linux runtime & test verification is deferred to a future release.
- **Read-Only Cover Art Loader**: Background thread reads `xbs_splash.png` (zero-copy RGB8 resized via Lanczos3 to `1280×720`) and `xbs_logo_480.png` (single-pass `96×96` rail texture + `64×64` runtime window icon) strictly read-only from `<game-dir>`.

### Lock-Free Theme Engine & Accessibility Pipeline (`src/native_ui/{theme,accessibility}.rs`)
- **Lock-Free 24-Slot Palette**: Raw active theme lives in `BASE_PALETTE` while effective colors live in `ACTIVE_SLOTS: [AtomicU32; 24]` — every widget reads colors via a single atomic load with zero mutex contention.
- **Color Vision Deficiency & WCAG Pipeline**: When `AccessibilityPrefs` activates Protanopia / Deuteranopia (Okabe-Ito), Tritanopia, Achromatopsia (stepped BT.709), or WCAG 2.1 AAA High-Contrast (`>= 7.0:1`), `accessibility.rs` recomputes `ACTIVE_SLOTS` in microseconds and applies Viénot/Machado daltonization to ANSI log spans (`ansi.rs`), dual-stroke `2.5 px` focus rings, non-color `[OK]`/`[WARN]`/`[ERR]`/`[LOCK]`/`[LIVE]` semantic prefixes, `0.85..=1.60` `pixels_per_point` zoom, `Reduced Motion` (zero spinner repaints), `Relaxed Spacing`, and **AccessKit UIA (Windows) / AT-SPI (Linux)** screen-reader roles (`Role::Tab`, `Role::Switch`, `Role::Status`, `Role::DisclosureTriangle`, `Role::RadioButton`, `Role::Button`).

---

## 7. Zero-Global-Hook Input Capture, XInput Navigation & Native Discord RPC

- **Zero Global Hooks (`src/host/key_capture.rs`)**: Never calls `SetWindowsHookEx` or `RIDEV_INPUTSINK`. Uses a `SetWindowSubclass` handler on the launcher's own `HWND` (`WM_APPCOMMAND`, `WM_SYSKEYDOWN`, and foreground-only `WM_INPUT` registered strictly while `KeyCaptureModal` is open and unregistered immediately via `RIDEV_REMOVE`).
- **Foreground-Only XInput Navigation (`src/host/gamepad_nav.rs`)**: Queries `XInputGetState(0..4)` strictly when `controller_nav_enabled == true`, the window has OS focus, `KeyCaptureModal` is closed, and GTA VI is not running (`0.0%` idle CPU when OFF).
- **Zero-Crate Native Discord Rich Presence (`src/services/settings/discord_rpc.rs`)**: Implements Discord's binary framing protocol (`opcode: u32 LE` + `length: u32 LE` + JSON: `HANDSHAKE`, `READY`, `SET_ACTIVITY`, `PING`, `CLOSE`) directly over Win32 Named Pipes (`\\.\pipe\discord-ipc-0..9`) on Windows and `$XDG_RUNTIME_DIR/discord-ipc-0..9` (plus Flatpak/Snap paths) Unix sockets on Linux — zero third-party Discord crates, zero threads when disabled.

---

## 8. Backend Services & Isolation Boundaries

All **14 namespaces** routed in `src/ipc/dispatch.rs`:

| Namespace | Module | Responsibility & Isolation Guarantees |
|---|---|---|
| `app:*` | `src/ipc/dispatch.rs` | Bootstrap metadata, dirty flag, native dialogs (`rfd`), Explorer/file-manager reveal, safe non-executable `open_path`, `LauncherPrefs` |
| `backups:*` | `src/core/backup.rs` | `.launcher/{backups,snapshots,baselines}` + read-only legacy `truekeys.ini.before-w4.bak`, manual checkpoints, unified diff, atomic restore |
| `launch:*` | `src/services/launcher/` | Read-only preflight (Agility SDK 1.621.0 SHA-256), `PLAY.cmd`-parity runner (Win32 + Linux Proton/Wine), `LARP_OWNED` entitlements, atomic save copy, license-gated setup |
| `shaders:*` | `src/services/shaders/` | `render.pack` / PSO / DirectStorage telemetry, cancellable incremental & clean full rebuild with `.bak` restore, PSO cache cleaner |
| `monitors:*` | `src/services/monitors/` | Display topology enumeration (Win32 GDI / Linux `xrandr`/`wlr-randr`/DRM), launch target persistence, live game & launcher window moving |
| `graphics:*` | `src/services/graphics/` | 138-key `settings.ini` schema (incl. 5 Tier 2 Ultrawide/HUD/Safezone/FOV keys), 10-section Engine Quality & RT, 5-way built-in/custom presets, `FlatWithSectionHints`, `rays.txt` sync |
| `controls:*` | `src/services/controls/` | Lossless 25-section `TrueKeysDoc` AST + 77 Simple-Mode descriptors, lazy `get_action_names`, `bindings.ini` 3-way arbitration, DualSense, 6 mod hotkeys, conflict matrix |
| `mods:*` | `src/services/mods/` | 6-layer discovery, `pelite` PE64 classifier, `.vmod`/`.zip`/`.7z` transactional installer & rollback, quarantine, 19+ mod configs, toggleable online updates + 1-click download, 32+ curated usage guides, VISE Integrity Doctor |
| `runners:*` | `src/services/runners/` | Shallow discovery, `MinimalPlusOverrides` & `RunnerLocal` isolation, 8-repo secure runner catalog downloader (`core::downloader`), on-demand SHA-256 inspect |
| `saves:*` | `src/services/saves/` | Binary `manifest` slot inspector, atomic `gta6hust.save_backup.v1` ZIP vault (512 MiB / 10,000-file limits), cross-console copy, non-admin NTFS Directory Junction / POSIX symlink custom folder routing |
| `portwatch:*` | `src/services/portwatch/` | Strict ETag `portwatch-vi.xyz` JSON tracker, `modeCounts` race ranking, local runner matching, 100-entry diff engine, 0%-idle `Condvar` scheduler |
| `settings:*` | `src/services/settings/` | Built-in + custom JSON themes, controller nav, native Discord RPC, GitHub PE64/SHA-256 self-updater, permission-gated local drive auto-finder, ultrawide layout mode, plus merged accessibility handlers |
| `accessibility:*` | `src/services/accessibility.rs` | Dedicated mirror of `get_accessibility`, `set_accessibility`, `reset_accessibility` (`WritePolicy::internal_state`, always editable even while running) |
| `logs:*` | `src/services/logs.rs` | Core + per-mod log discovery, bounded 2 MiB head+tail `LogCorpus` & 4 MiB tail reads, NUL stripping, 75 ms live tailer, diagnostic ZIP export |

---

## 9. Memory Optimization Architecture & Verified `v1.2.0` Benchmarks

`v1.2.0` introduces a dedicated RAM & binary-size optimization pass (`feat/ram-opt`) while **preserving `accesskit` screen-reader support** and zero-lag responsiveness:

### Optimization Techniques
1. **Size-Optimized Release Profile (`Cargo.toml`)**: `lto = "fat"`, `codegen-units = 1`, `strip = "symbols"`, `opt-level = "s"`, `panic = "abort"`.
2. **Native Windows Font Loading**: Removed redundant bundled Ubuntu/Hack `default_fonts` on Windows (`FontDefinitions::empty()` loading native `Segoe UI` / `Cascadia Mono`), saving `~675 KiB` in `.rdata` and eliminating duplicated font raster atlases.
3. **Zero-Copy RGB8 Textures**: Cover splash resized directly to `1280×720` (Lanczos3 RGB8) and Left Rail logo scaled single-pass to `96×96` (`-96%` GPU/CPU texture RAM vs `512×512` RGBA8) + `64×64` icon.
4. **Uniform `LauncherView::on_leave` Buffer Shrinking**: Navigating away from heavy views shrinks transient caches, raw config buffers, and log rings cleanly.
5. **Lazy Payload Splitting & Bounded Log Corpus**: `controls:get_state` defaults to `include_vk_table: false` and defers `truekeys-names-1.txt` autocomplete to `controls:get_action_names`; `LogCorpus::load` uses a bounded 2 MiB head+tail read.
6. **Soft Working-Set Trim**: One-shot Win32 `SetProcessWorkingSetSizeEx` soft trim after startup warmup, on window minimize (`WM_SIZE` `SIZE_MINIMIZED`), and on game launch — reclaiming cold initialization pages immediately without hurting interactive latency.

### Verified Before vs. After Measurements (Identical Windows x64 Sandbox w/ Cover Art & Configs)

| Metric | Previous WebView2 Build | `v1.1.0` Pure-Native Rust | **`v1.2.0` Pure-Native Rust (Optimized)** | Delta (`v1.1.0` → `v1.2.0`) |
|---|---:|---:|---:|---:|
| **Process Count** | `7` (`1` host + `6` `msedgewebview2.exe`) | `1` standalone `.exe` | **`1` standalone `.exe` (`0` child)** | 100% Native |
| **Release Binary Size** | *(WebView2 runtime external)* | `17.23 MB` (`18,069,504 B`) | **`10.94 MB` (`11,474,944 B`)** | **-36.5%** *(unified all-9-views + AccessKit)* |
| **Steady Idle Private RAM** | `~255–289 MB` | `130.52 MB` *(w/ cover art)* | **`118.45 MB`** *(incl. ~70–75 MB fixed OpenGL ICD; `-0.04 MB` 24s drift)* | **-12.07 MB (-9.2%)** |
| **Steady Idle Working Set** | `~375–395 MB` | `97.56 MB` | **`14.33–16.85 MB`** | **-80.7 to -83.2 MB (-82.7% to -85.3%)** |
| **Steady-State Idle CPU** | `0.30%–0.64%` | `0.30%` avg | **`0.25%` avg** (`0.00%` on 9/12 samples) | Preserved `< 1%` PASS |
| **OS Handles / Threads** | `3,337+` / `181–206` | `401` / `20` | **`561` / `23`** *(full unified 9-view app)* | `~6×` fewer handles · `~8×` fewer threads |
