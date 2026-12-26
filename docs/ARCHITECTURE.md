# Architecture Overview

**GTA6HUST Launcher** is a **100% pure-native Rust Windows desktop application** built on [`eframe`](https://github.com/emilk/egui) `0.38.1` / `egui 0.38.1` (`glow` OpenGL backend), `image 0.25`, `rfd 0.18`, and direct Win32 APIs (`windows 0.62` / `windows-sys 0.61`). It ships as a single standalone x64 executable with **zero WebView2, zero Chromium, zero Electron, and zero JavaScript/Node.js runtime**.

---

## Table of Contents

1. [System Topology](#1-system-topology)
2. [Event-Driven Async RPC & Repaint Pipeline](#2-event-driven-async-rpc--repaint-pipeline)
3. [Core Persistence, Lossless Patching & Atomic I/O](#3-core-persistence-lossless-patching--atomic-io)
4. [Race-Free Lock Monitoring & Crash Recovery](#4-race-free-lock-monitoring--crash-recovery)
5. [Win32 Native Host, Typography & Cover Art Pipeline](#5-win32-native-host-typography--cover-art-pipeline)
6. [Zero-Global-Hook Input Capture & On-Demand XInput](#6-zero-global-hook-input-capture--on-demand-xinput)
7. [Backend Services & Isolation Boundaries](#7-backend-services--isolation-boundaries)
8. [Native UI Shell & Memory-Bounded Streaming](#8-native-ui-shell--memory-bounded-streaming)
9. [Verified Runtime Soak Benchmarks](#9-verified-runtime-soak-benchmarks)

---

## 1. System Topology

```mermaid
flowchart TD
    UI["eframe 0.38.1 / egui 0.38.1 Glow GPU UI Thread"]
    Bridge["RpcClient (4 Worker Threads)"]
    Events["EventEmitter (crossbeam_channel + request_repaint)"]
    Host["Win32 Native Host (DWM Vice-Noir Titlebar + HwndKeyCapture)"]
    Cover["Async Cover-Art Loader (Read-Only from game-dir.txt)"]
    Dispatch["ipc::dispatch::dispatch (9 Typed Namespaces)"]

    subgraph Core["src/core — Safety & Storage Primitives"]
        Paths["LauncherPaths (assert_not_inside_game_dir)"]
        IniPatch["3-Mode Lossless ini_patch + Luau Table Patcher"]
        ConfigIO["config_io (PathLocks Mutex + MoveFileExW + Auto-Backup)"]
        Locks["LockMonitor (Adaptive 2000ms/500ms + DELETE_ON_CLOSE)"]
        Backup["Backup Vault (.launcher/backups, snapshots, baselines)"]
        Prefs["LauncherPrefs (.launcher/launcher-prefs.json)"]
    end

    subgraph Services["src/services — Domain Engines"]
        Launch["launcher (Preflight, PLAY.cmd-Parity Runner, Setup)"]
        Shaders["shaders (Status, Cancellable Rebuild, PSO Cache Cleaner)"]
        Graphics["graphics (133-Key Schema, Presets, rays.txt Sync)"]
        Controls["controls (TrueKeys AST, bindings.ini, DualSense, Hotkeys, Conflicts)"]
        Mods["mods (6-Layer Discovery, pelite PE64, .vmod/.zip/.7z, Integrity Doctor)"]
        Runners["runners (Shallow Discovery, EnvPolicy Isolation)"]
        Logs["logs (NUL-Sanitized Tail, 75ms Live Stream, Diag ZIP)"]
    end

    UI -->|"rpc.call(tag, cmd, params)"| Bridge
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

## 2. Event-Driven Async RPC & Repaint Pipeline

A core design goal of GTA6HUST Launcher is **near-zero idle CPU usage** while remaining instantaneously responsive to filesystem operations, archive decompression, SHA-256 hashing, and live log streams.

```mermaid
sequenceDiagram
    participant UI as egui UI Thread
    participant RPC as RpcClient (4 Workers)
    participant Svc as Backend Service
    participant IO as Atomic Config I/O
    participant Emit as EventEmitter

    UI->>RPC: call("gfx:apply", "graphics:apply_changes", params)
    Note over UI: UI thread returns immediately (never blocks)
    RPC->>Svc: dispatch("graphics:apply_changes", params, &ctx)
    Svc->>IO: patch_ini_file(FlatWithSectionHints)
    IO-->>Svc: WriteOutcome (sha256, backup_id)
    Svc-->>RPC: Ok(Value)
    RPC->>UI: enqueue RpcResponseMsg + egui_ctx.request_repaint()
    Note over UI: Wakes from idle sleep, drains responses, paints 1 frame

    par Background Process / Log / Progress Push
        Svc->>Emit: emit("log_chunk" / "shader_progress" / "game_state_changed")
        Emit->>UI: send HostEvent + egui_ctx.request_repaint()
    end
```

### Key Properties
- **Zero Blocking on UI Thread**: Every file scan, archive extraction, PE inspection, process spawn, and native dialog (`rfd`) executes on the 4-thread `RpcClient` worker pool (`rpc-worker-0..3`) or dedicated stream threads.
- **Zero Idle Polling**: `LauncherApp::ui()` **never** calls `ctx.request_repaint()` unconditionally. Repaints occur strictly on OS input events, RPC response delivery, `EventEmitter` push events, active toast countdowns (`250 ms`), active Shader Rebuild elapsed timer (`500 ms` strictly while building), active Key Capture pad polling (`33 ms`), or screenshot QA settling.
- **Typed Error Contract**: Every service returns `ApiResult<serde_json::Value>` using the 8-variant `ErrorCode` enum (`LOCKED`, `VALIDATION`, `CONFLICT`, `IO`, `PREFLIGHT`, `EXTERNAL_GAME_FILES`, `NOT_FOUND`, `INTERNAL`).

---

## 3. Core Persistence, Lossless Patching & Atomic I/O

### 3.1 Path Isolation (`src/core/paths.rs`)
`LauncherPaths` centralizes all port, profile, `.larp-root`, and `.launcher\` paths and enforces two non-negotiable write guards:
1. `assert_not_inside_game_dir(target)`: Canonicalizes (or normalizes non-existent tails of) both `<game-dir>` and `target`, strips Windows verbatim `\\?\` prefixes, and performs case-insensitive component comparison. Any write inside `<game-dir>` fails immediately with `ErrorCode::ExternalGameFiles`.
2. `assert_writable_launcher_target(target)`: Confines all mutations strictly within `<ROOT>` or `<KEEP>` and hard-blocks protected zero-touch paths (`PLAY.cmd`, `source\`, `backups\`, `bin\.backup\`, `bin\plugins\.backup\`, `bin\.vise-install-manifest.json`, `bin\profiles\`).

### 3.2 3-Mode Lossless INI & Luau Patcher (`src/core/ini_patch.rs`)
Standard INI serializers destroy comments, reorder sections, normalize line endings, and introduce key-shadowing bugs. `ini_patch` operates directly on raw lines:
- Preserves UTF-8 BOM, CRLF vs LF line endings, trailing newline behavior, blank lines, `#` and `;` full-line and inline comments (without misinterpreting `#RRGGBB` hex colors), key casing, and preferred separator style (` = ` vs `=`).
- **`IniPatchMode::FlatWithSectionHints`**: Used for `settings.ini`. Matches Hustler's file-wide `rposition` lookup by updating the **last** matching key anywhere in the file first (preventing legacy `[untested]` keys such as `shadow_soft_shadows` from silently overriding a new `[picture]` entry) and inserting into the hinted section only when absent file-wide.
- **`IniPatchMode::SectionScoped`**: Used for `vise.ini`, `ViceHook.ini`, `WardrobeStudio.ini`, and sectioned mod configs. Matches and inserts strictly within `[section]`.
- **`IniPatchMode::Flat`**: Used for section-less files (`bindings.ini`, `DrivingOverhaul.ini`, `Kerosene\settings.ini`, `trunk_outfits.txt`).
- **Surgical Luau Patcher (`patch_luau_settings_table`)**: Locates `local SETTINGS = { ... }` by brace depth (ignoring `--` comments and quoted strings) and rewrites only target values while keeping indentation, trailing commas, and inline Lua comments intact.
- **Root `.txt` Formatter (`format_root_txt`)**: Emits strict CRLF (`\r\n`) for `PLAY.cmd` parity.

### 3.3 Per-Path Mutex & Crash-Safe Atomic Replacement (`src/core/config_io.rs`)
Multiple studio views edit shared files (for example, `settings.ini` is written by both Graphics Studio and Controls Lab's DualSense panel; `DrivingOverhaul.ini` and `ViceHook.ini` are editable from both Controls Lab and Mod Manager). `config_io` guarantees serialized, crash-safe writes:

1. **Per-Path Mutex (`PathLocks`)**: Canonical lower-cased path maps to an `Arc<Mutex<()>>`, serializing concurrent writers on the exact same file.
2. **Lock Enforcement (`WritePolicy`)**: Checks `ctx.locks.is_game_running()` before writing — rejecting with `ErrorCode::Locked` unless the file is explicitly eligible for opt-in live reload (`LiveReloadPolicy::RequiresOptIn` + `allow_live_reload == true`) or internal launcher state.
3. **Compare-Before-Write No-Op**: If patched bytes equal the existing file byte-for-byte, returns `changed: false` without touching disk or creating redundant backups.
4. **Automatic Pre-Write Backup**: Snapshots the previous file into `.launcher\backups\<ts>_<domain>_<reason>_<seq>\` (pruning unpinned auto-backups past 50).
5. **Atomic Replace**: Writes to `<filename>.launcher.tmp.<pid>.<nonce>` in the same directory, calls `flush()` + `sync_all()`, and executes Win32 `MoveFileExW(src, dst, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`.

---

## 4. Race-Free Lock Monitoring & Crash Recovery

Implemented in `src/core/locks.rs` for 100% parity with `PLAY.cmd` and `alone.rs`:

- **Race-Free `probe_playing_lock(path)`**: Checks `path.exists()` first, then opens with `write(true).share_mode(0)` **without** `create(true)` or `truncate(true)`.
  - `ERROR_SHARING_VIOLATION` (`32`) or `ERROR_ACCESS_DENIED` (`5`) → live lock held (`true`).
  - `Ok(_)` → stale 0-byte leftover file from a force-killed `PLAY.cmd` (`false`). Never creates or races `alone.rs`.
- **Kernel-Managed `GameLockGuard`**: Acquires the opposite console's `playing` file (`THEIRS\playing`) with `FILE_SHARE_NONE | FILE_FLAG_DELETE_ON_CLOSE` (`0x0400_0000`). Windows deletes the lock automatically even if the launcher crashes or is terminated in Task Manager.
- **Adaptive Zero-Allocation Process Scan**: Background thread (`game-lock-monitor`) uses Win32 `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS)` comparing UTF-16 `szExeFile` slices directly against ASCII process names without heap allocation (`larp.exe`, `phone-kit-host.exe`, `shadermaker.exe`, `hustler.exe`, `vodka.exe`, `victory.exe`, plus any active custom runner executable).
  - Polls every **2000 ms** when idle, accelerating to **500 ms** when a game or shader compiler is running (sleeping in 100 ms chunks for instant shutdown).
  - Emits `game_state_changed` only when the snapshot actually changes.
- **Win32 Job Object Tracking**:
  - Spawned game processes (`services::launcher::runner`) are attached to a Win32 Job Object **without** `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, so closing the launcher never kills a running game session.
  - Spawned shader compiler processes (`services::shaders`) are attached to a Win32 Job Object **with** `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, so clicking **Cancel Build** (`TerminateJobObject`) or closing the launcher cleanly terminates `shadermaker.exe` and all worker children without orphans and restores `render.pack.bak` when interrupted.
- **Full Vanilla Crash Recovery (`reconcile_crash_recovery`)**: Before swapping `bin\xinput1_4.dll` → `bin\xinput1_4.dll.off`, the launcher writes `.launcher\crash-recovery.json`. On next startup (if no game process is running), any interrupted swap is automatically restored before the UI opens and surfaced via a toast notification.

---

## 5. Win32 Native Host, Typography & Cover Art Pipeline

Implemented in `src/host/window.rs` and `src/native_ui/theme.rs`:

- **Dark Vice-Noir Window Chrome**: Uses `raw-window-handle 0.6` to extract the Win32 `HWND` on the first frame and applies Windows 11 DWM attributes:
  - `DWMWA_USE_IMMERSIVE_DARK_MODE (20)` = `1`
  - `DWMWA_CAPTION_COLOR (35)` = `#130D21` (`0x00210D13` BGR)
  - `DWMWA_TEXT_COLOR (36)` = `#F8F2FF` (`0x00FFF2F8` BGR)
- **Monitor-Aware Sizing**: Clamps the default `1360×860` logical viewport to the primary monitor's DPI-adjusted work area (`GetMonitorInfoW` + `GetDpiForSystem`), with a `1280×800` minimum logical size.
- **Authentic Windows 11 Typography**: Loads `segoeui.ttf` / `SegUIVar.ttf` (Proportional), `seguisb.ttf` (custom `"semibold"` family for headings & buttons), and `CascadiaMono.ttf` / `consola.ttf` (Monospace) directly from `%SystemRoot%\Fonts`, keeping `egui`'s bundled fallback glyphs intact.
- **Zero-Game-Assets Icon & Runtime Cover Art**:
  - The compiled executable embeds a 100% original procedural 5-size (16/32/48/64/256 px) Vice-Noir `"VI"` `assets/icon.ico` (wired via `winresource` in `build.rs` and decoded into `ViewportBuilder::with_icon`).
  - At startup, `spawn_cover_art_loader` runs on a background thread (`gta6-cover-loader`) and reads `xbs_splash.png` (resized up to 1920 px wide) and `xbs_logo_480.png` (512 px GPU texture + 64×64 runtime `ViewportCommand::Icon`) **strictly read-only** from the user's local `<game-dir>` configured in `game-dir.txt`. When `game-dir.txt` is absent, a clean Vice-Noir procedural fallback renders instead.

---

## 6. Zero-Global-Hook Input Capture & On-Demand XInput

Implemented in `src/host/key_capture.rs`:

- **Zero Global Hooks**: The launcher **never** calls `SetWindowsHookEx` (`WH_KEYBOARD_LL` / `WH_MOUSE_LL`) and **never** registers `RIDEV_INPUTSINK`. Anti-cheat software, background windows, and other applications are completely unaffected.
- **HWND-Only Subclass (`HwndKeyCapture`)**: Installs a `SetWindowSubclass` handler on the launcher's own window (removed cleanly via `RemoveWindowSubclass` in `Drop`):
  - **`WM_APPCOMMAND`**: Always swallows Mouse4/Mouse5 browser back/forward navigation on the launcher HWND, emitting `key_captured` (`VK 0x05` / `0x06`) when capture mode is active.
  - **`WM_SYSKEYDOWN`**: Captures `LAlt`/`RAlt` (`0xA4`/`0xA5`) and `F10` (`0x79`) without activating the system menu while capturing.
  - **Foreground-Only `WM_INPUT`**: Registers raw keyboard input (`dwFlags: 0`, explicitly NO `RIDEV_INPUTSINK`) only while the Key Capture modal is open, verifying `GetForegroundWindow() == hwnd` before resolving sided modifiers (`LShift`/`RShift` via scan code `0x36`, `LCtrl`/`RCtrl`, `LAlt`/`RAlt`), `PrintScreen`, `F10`, `ScrollLock`, `CapsLock`, and `Numpad*`. Unregisters immediately via `RIDEV_REMOVE` when capture ends.
- **On-Demand XInput Polling (`poll_xinput_buttons`)**: Queries Win32 `XInputGetState(0..4)` (including analog triggers `bLeftTrigger > 120` / `bRightTrigger > 120`) **strictly while the Key Capture modal is open in `pad_single` or `pad_combo` mode** (at ~33 ms intervals). Zero gamepad polling occurs anywhere else in the launcher.

---

## 7. Backend Services & Isolation Boundaries

All 9 namespaces are routed in `src/ipc/dispatch.rs`:

| Namespace | Module | Responsibility & Key Isolation Guarantees |
|---|---|---|
| `app:*` | `src/ipc/dispatch.rs` | Bootstrap metadata, dirty flag, native file/folder pickers (`rfd`), Explorer reveal, safe non-executable `open_path`, `LauncherPrefs` persistence |
| `backups:*` | `src/core/backup.rs` | Lists `.launcher/{backups,snapshots,baselines}` + read-only legacy `backups\truekeys.ini.before-w4.bak`, manual bundles, unified diff, atomic restore (with pre-restore snapshot), delete (blocked for baselines/legacy) |
| `launch:*` | `src/services/launcher/` | Read-only preflight (incl. Agility SDK 1.621.0 SHA-256 check), direct `PLAY.cmd`-parity process runner, isolated external runner env policy, atomic first-run save copy, license-gated setup wizard |
| `shaders:*` | `src/services/shaders/` | Shader pack & cache telemetry (`render.pack`, `render.pack.txt`, PSO cache, resumable parts, DirectStorage), cancellable `shadermaker.exe` incremental & clean full rebuild with `.bak` auto-restore, PSO pipeline cache cleaner |
| `graphics:*` | `src/services/graphics/` | 133-key `settings.ini` schema, `FlatWithSectionHints` writer, Series S 1080p bootstrap, active-console-only `rays.txt` sync, user presets, curated `LARP_*` env schema |
| `controls:*` | `src/services/controls/` | Lossless 25-section `TrueKeysDoc` AST + 77 atomic Simple-Mode descriptors, `bindings.ini` 3-way arbitration, DualSense settings + env, 6 mod hotkey editors, 4-dialect `vk_map`, context-aware conflict matrix |
| `mods:*` | `src/services/mods/` | Read-only 6-layer discovery, `pelite` PE64 classifier, `.vmod`/`.zip`/`.7z`/loose transactional staging & rollback, `.disabled/` vs `.launcher/disabled-staging/` quarantine, 17-config editor, NUL-sanitized `vise.log` health, 156-file VISE Integrity Doctor |
| `runners:*` | `src/services/runners/` | Strictly shallow fixed-sentinel sibling & `%LOCALAPPDATA%` discovery (auto-disabled under `%TEMP%`), on-demand SHA-256 strictly in `inspect`, `EnvPolicy::MinimalPlusOverrides` & `DataDirMode::RunnerLocal` isolation, interactive `.cmd` console detection |
| `logs:*` | `src/services/logs.rs` | Discovers core + per-mod logs, caps tail reads at 4 MiB, strips embedded `\x00` NUL bytes, 75 ms live tailer with 256 KiB carry cap, diagnostic ZIP export inside `.launcher\` |

---

## 8. Native UI Shell & Memory-Bounded Streaming

- **View Trait (`src/native_ui/views/mod.rs`)**: All 6 views (`HomeView`, `RunnersView`, `GraphicsView`, `ControlsView`, `ModsView`, `DiagnosticsView`) implement `LauncherView` (`on_enter`, `on_rpc_response`, `on_event`, `ui`, `save_draft`, `discard_draft`).
- **O(1) Virtualized Rendering**: All long scrolling feeds (Live Console Drawer, Diagnostics Log Inspector, Setup Wizard Log, Shader Rebuild Log, VISE Core Integrity Doctor) render via `ScrollArea::show_rows()`, drawing only visible rows regardless of buffer size.
- **Strictly Bounded Buffers & Streams**:
  - Child stdout/stderr readers use `crossbeam_channel::bounded(4096)` and batch `log_chunk` emissions every `75 ms` (or `64 KiB`).
  - Line/progress carry buffers (`setup.rs`, `logs.rs`, `shaders/mod.rs`) split on both `\r` and `\n` and cap unterminated lines at **256 KiB**.
  - UI `VecDeque<String>` log rings are capped at `4,000` lines (Live Console & Log Inspector) and `600` lines (Setup Wizard & Shader Rebuild).
  - Leaving `Route::Diagnostics` or exiting the app deterministically sends `logs:unsubscribe_live` to terminate any background log-tailer thread.
- **Dirty-Close & Launch Guard**: Unsaved drafts across views update `SharedAppState::dirty_drafts` and `AppContext::dirty`. Attempting to close the window (`ViewportCommand::CancelClose`) or launch the game opens the `diff_confirm` review modal first.

---

## 9. Verified Runtime Soak Benchmarks

Measured by `@perf-auditor` on Windows x64 (32-thread host, 24-second steady-state idle soak against an isolated `%TEMP%` fixture) comparing the pure-native `eframe`/`egui` release binary against the previous WebView2 architecture:

| Metric | Previous WebView2 Architecture | Pure-Native Rust GPU (`eframe 0.38.1`) | Improvement / Result |
|---|---:|---:|---|
| **Process Count** | `7` (`1` host + `6` `msedgewebview2.exe`) | **`1` standalone process (`0` child / `0` WebView2)** | 100% Native |
| **Steady-State Idle CPU** (`t = 6s..24s`, 10 samples) | `0.30%–0.64%` combined (1-core) | **`0.30%` avg (`0.00%–0.76%` peak) 1-core / `0.010%` sys** (`6/10` intervals `0.00%`) | `< 1%` PASS |
| **Private RAM** (`t = 2s → 24s`) | `~255–289 MB` total | **`120.0 → 120.0 MB`** (`0.0 MB` drift) | **>53% less RAM · Flat** |
| **Working Set RAM** (`t = 2s → 24s`) | `~375–395 MB` total | **`97.0 → 97.0 MB`** (`0.0 MB` drift) | **~4× less WS · Flat** |
| **OS Handle Count** (`t = 0 → 24s`) | `3,337+` total | **`401 → 401`** (`0` drift) | **8.3× fewer handles** |
| **OS Thread Count** (`t = 0 → 24s`) | `181–206` total | **`20 → 20`** (`0` drift) | **9.5× fewer threads** |
| **Clean Shutdown (`CloseMainWindow`)** | `21–22 ms` | **`95 ms` (`ExitCode = 0`, `0` orphans)** | Clean PASS |
