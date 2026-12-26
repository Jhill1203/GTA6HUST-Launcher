# Development & Contributor Guide

This guide covers building **GTA6HUST Launcher** from source on Windows, running the isolated test suite, using the native GPU visual QA screenshot harness, navigating the module layout, and upholding the project's safety and performance invariants.

---

## Table of Contents

1. [Prerequisites](#1-prerequisites)
2. [Building & Running from Source](#2-building--running-from-source)
3. [Running the Isolated Test Suite](#3-running-the-isolated-test-suite)
4. [CLI Flags & Native GPU Visual QA Workflow](#4-cli-flags--native-gpu-visual-qa-workflow)
5. [Repository & Module Ownership Map](#5-repository--module-ownership-map)
6. [Mandatory Engineering & Safety Invariants](#6-mandatory-engineering--safety-invariants)
7. [License (`MITNC-1.0`)](#7-license-mitnc-10)

---

## 1. Prerequisites

GTA6HUST Launcher is **100% pure Rust** — there is **no Node.js, no npm, no WebView2 SDK, and no browser build step**.

- **OS**: Windows 10 or Windows 11 (64-bit, `x86_64-pc-windows-msvc`).
- **Rust Toolchain**: Rust `1.95+` (Rust **2024 edition** declared in `Cargo.toml`) via [rustup](https://rustup.rs/).
- **C++ Build Tools**: Visual Studio 2022 Build Tools with the *Desktop development with C++* workload and Windows 10/11 SDK (needed for MSVC linking and `winresource` icon embedding).
- **OpenGL 3.2+ GPU Driver**: Used by `eframe`'s `glow` backend.

---

## 2. Building & Running from Source

All Cargo commands run inside the repository root (`H:\GTA6HUST\launcher\` when developing alongside a local port):

```powershell
# Type-check with zero warnings
cargo check --bin GTA6HUST-Launcher

# Run the entire unit & integration test suite (isolated in %TEMP%)
cargo test --bin GTA6HUST-Launcher

# Build optimized standalone release binary (LTO thin, single codegen unit, stripped symbols)
cargo build --release
```

The standalone release binary is emitted at:
```text
target\release\GTA6HUST-Launcher.exe
```

### Running Against a Sandbox / Port Folder
- **Default root detection**: Without `--root`, `LauncherPaths::resolve_default_root()` checks the executable's directory and walks up ancestor directories looking for `PLAY.cmd` or `bin\larp.exe`, falling back to the current working directory.
- **Explicit root override**: Always pass `--root <dir>` during development so you never accidentally mutate a live port installation:
  ```powershell
  .\target\release\GTA6HUST-Launcher.exe --root "$env:TEMP\gta6hust-dev-sandbox"
  ```

### Release Profile (`Cargo.toml`)
```toml
[profile.release]
lto = "thin"
codegen-units = 1
strip = "symbols"
opt-level = 2
```
Also note `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` in `src/main.rs`: debug builds attach a console window for `eprintln!` diagnostics, whereas release builds launch cleanly without a console window.

---

## 3. Running the Isolated Test Suite

```powershell
# Run all tests
cargo test --bin GTA6HUST-Launcher

# Run a specific service module's tests
cargo test --bin GTA6HUST-Launcher services::graphics
cargo test --bin GTA6HUST-Launcher services::controls
cargo test --bin GTA6HUST-Launcher services::mods
cargo test --bin GTA6HUST-Launcher services::runners
cargo test --bin GTA6HUST-Launcher services::shaders
cargo test --bin GTA6HUST-Launcher services::launcher
cargo test --bin GTA6HUST-Launcher services::logs
cargo test --bin GTA6HUST-Launcher core::
```

### Test Isolation Rules
Every test in this repository follows strict filesystem and process safety guarantees:
1. **Isolated `%TEMP%` Fixtures Only**: All tests create ephemeral fixtures via `tempfile::TempDir` and construct contexts via `AppContext::new_for_test(root)` (which wires `EventEmitter::noop()` and requires no GPU/window).
2. **Automatic `%LOCALAPPDATA%` Isolation**: `services::runners::discovery::is_under_temp_dir()` automatically disables `%LOCALAPPDATA%` runner scanning whenever `paths.root()` resides inside `%TEMP%`.
3. **Simulated Lock Testing**: `ctx.locks.set_test_locked(locked, truekeys_loaded, bindings_active)` exercises `423 LOCKED` and live-reload guardrails without spawning `larp.exe`.
4. **In-Memory PE64 Fixtures**: `services::mods::pe_inspect::test_pe_builder::build_minimal_pe64()` synthesizes valid PE64 headers in memory so tests never read live binaries from `bin\`.
5. **Never Spawn Real Port Tools**: Tests must NEVER invoke real `PLAY.cmd`, `larp.exe`, `hustler.exe`, or `shadermaker.exe` against a real GTA6HUST directory.

---

## 4. CLI Flags & Native GPU Visual QA Workflow

The launcher ships with a built-in native GPU screenshot harness (`src/main.rs` + `LauncherApp::handle_screenshot_qa` in `src/native_ui/mod.rs`) that renders real OpenGL frames, waits for active-view hydration plus 6 layout settle frames, saves a lossless RGBA8 PNG, and exits cleanly (`ExitCode = 0`).

### Supported CLI Flags

| Flag | Values / Default | Purpose |
|---|---|---|
| `--root <dir>` / `--root=<dir>` | Path (default: auto-detected port root) | Override target GTA6HUST root directory |
| `--screenshot-view=<route>` | `home`, `runners`, `graphics`, `controls`, `mods`, `diagnostics` | Capture a single native GPU screenshot of the view and exit |
| `--screenshot-size=<WxH>` | `640x480`..`3840x2160` (default `1280x800`) | Logical viewport dimensions for screenshot capture |
| `--screenshot-state=<state>` | `diff_confirm`, `safe_launch`, `setup_wizard`, `console_open`, `key_capture`, `mod_install`, `shader_rebuild` (`home` or `diagnostics`) | Deterministically open a modal or UI state before capture |
| `--screenshot-out=<path.png>` | Path (default `%TEMP%\gta6hust-<view>.png`) | Destination PNG file path |

### Example Visual QA Capture Commands

```powershell
$exe = ".\target\release\GTA6HUST-Launcher.exe"
$sandbox = "$env:TEMP\gta6hust-qa"

# Capture Launch Hub at 1280x800 and 1920x1080
& $exe --root $sandbox --screenshot-view=home --screenshot-size=1280x800 --screenshot-out="$sandbox\home_1280.png"
& $exe --root $sandbox --screenshot-view=home --screenshot-size=1920x1080 --screenshot-out="$sandbox\home_1920.png"

# Capture deterministic modals
& $exe --root $sandbox --screenshot-view=controls --screenshot-state=key_capture --screenshot-out="$sandbox\key_capture.png"
& $exe --root $sandbox --screenshot-view=mods --screenshot-state=mod_install --screenshot-out="$sandbox\mod_install.png"
& $exe --root $sandbox --screenshot-view=home --screenshot-state=shader_rebuild --screenshot-out="$sandbox\shader_rebuild.png"
```

### How Active-Route Readiness Works
- Only the currently active route is permitted to flip `state.view_ready_for_screenshot = true` once its initial RPC calls complete (preventing an inactive view from triggering premature capture).
- The harness waits until `cover_art_loaded && preflight.is_some() && view_ready_for_screenshot` for **6 consecutive settle frames** (with a 4-second fallback timeout), calls `ctx.request_screenshot(...)`, writes the PNG via `image::save_buffer`, and triggers `emitter.request_force_close()`.

---

## 5. Repository & Module Ownership Map

```text
launcher/
├── Cargo.toml                         # Pure-native Rust deps (eframe 0.38, egui 0.38, windows 0.62, pelite, zip, sevenz-rust2)
├── Cargo.lock                         # Pinned dependency lockfile
├── build.rs                           # Windows resource embedding (assets/icon.ico + version info)
├── LICENSE                            # MIT + NO CLAUDE License (MITNC-1.0)
├── README.md                          # Project landing page & documentation hub
├── assets/
│   └── icon.ico                       # Original procedural 5-size Vice-Noir "VI" app icon (0 game assets)
├── docs/
│   ├── ARCHITECTURE.md                # Pure-native architecture, diagrams & runtime benchmarks
│   ├── USER_GUIDE.md                  # End-user manual for every view & workflow
│   ├── IPC_API.md                     # Complete internal command, error & event reference
│   ├── CONFIG_AND_MOD_FORMATS.md      # File formats, INI/Luau/vmod specs & traps
│   └── DEVELOPMENT.md                 # This guide
└── src/
    ├── main.rs                        # CLI parsing, crash-recovery reconciliation, eframe startup
    ├── core/
    │   ├── paths.rs                   # LauncherPaths, ConsoleTier, .larp-root, hard write-guards
    │   ├── ini_patch.rs               # 3-mode lossless INI patcher, Luau table patcher, CRLF root txt
    │   ├── config_io.rs               # PathLocks mutex, WritePolicy, MoveFileExW atomic replace, NUL sanitizer
    │   ├── locks.rs                   # LockMonitor (adaptive 2000/500ms), GameLockGuard, crash recovery
    │   ├── backup.rs                  # Backup Vault (auto/manual/baseline/snapshot/legacy) + backups:* IPC
    │   └── prefs.rs                   # LauncherPrefs (.launcher/launcher-prefs.json)
    ├── host/
    │   ├── window.rs                  # Win32 DWM dark Vice-Noir titlebar, DPI clamp, Win11 fonts, cover loader
    │   └── key_capture.rs             # Zero-global-hook HWND subclass (WM_APPCOMMAND/SYSKEYDOWN/WM_INPUT) + XInput
    ├── ipc/
    │   ├── protocol.rs                # ErrorCode, ApiError, ApiResult, HostEvent, EventEmitter
    │   └── dispatch.rs                # AppContext, 9-namespace router, app:* commands
    ├── services/
    │   ├── launcher/                  # launch:* (preflight.rs, runner.rs, setup.rs)
    │   ├── shaders/                   # shaders:* (status telemetry, cancellable rebuild, PSO cache cleaner)
    │   ├── graphics/                  # graphics:* (133-key schema.rs, presets.rs, mod.rs)
    │   ├── controls/                  # controls:* (truekeys.rs, bindings.rs, mod_hotkeys.rs, conflicts.rs, vk_map.rs)
    │   ├── mods/                      # mods:* (discovery.rs, installer.rs, toggle.rs, vmod.rs, pe_inspect.rs, mod_configs.rs, health.rs, registry.rs)
    │   ├── runners/                   # runners:* (discovery.rs, store.rs, mod.rs)
    │   └── logs.rs                    # logs:* (sanitized tail, live tailer, diag ZIP export)
    └── native_ui/
        ├── mod.rs                     # LauncherApp (eframe::App), left rail, console drawer, toasts, screenshot QA
        ├── bridge.rs                  # Non-blocking 4-thread RpcClient
        ├── state.rs                   # SharedAppState, Route, DirtyDraft, modal states
        ├── theme.rs                   # Vice-Noir palette & typography
        ├── widgets.rs                 # Reusable GPU widgets, sunset CTA, vector icons, cropped cover painter
        ├── ansi.rs                    # Safe ANSI SGR + NUL-strip LayoutJob renderer
        ├── views/                     # home.rs, runners.rs, graphics.rs, controls.rs, mods.rs, diagnostics.rs
        └── modals/                    # diff_confirm.rs, license_setup.rs, key_capture.rs, mod_install.rs, shader_rebuild.rs
```

---

## 6. Mandatory Engineering & Safety Invariants

Contributions and modifications MUST preserve every invariant below:

1. **Zero WebView / Browser Dependencies**: Never add `wry`, `tao`, `webview2-com`, `chromium`, or `rust-embed` UI bundles. Verify with `cargo tree --edges normal`.
2. **Zero Global Hooks**: Never call `SetWindowsHookEx` (`WH_KEYBOARD_LL` / `WH_MOUSE_LL`) and never pass `RIDEV_INPUTSINK` to `RegisterRawInputDevices`. Input capture stays strictly scoped to the foreground launcher `HWND`.
3. **Zero Unconditional Repaints**: Never call `ctx.request_repaint()` unconditionally inside any `ui()` function. Background work wakes the UI via `RpcClient` or `EventEmitter`. XInput polling runs ONLY while `KeyCaptureModal` is open in pad mode.
4. **Hard Read-Only `<game-dir>` & Zero-Touch Paths**: Every write, rename, or delete MUST pass `ctx.paths.assert_writable_launcher_target()` (which calls `assert_not_inside_game_dir()`). Never mutate `<game-dir>`, `PLAY.cmd`, `source\`, `backups\`, or `.vise-install-manifest.json`.
5. **Strict `423 LOCKED` During Active Sessions**: Never write `settings.ini`, root `.txt` files, runners, shader packs, or restart-only mod configs while `ctx.locks.is_game_running()` is true. Hot-reloadable control/mod configs require explicit `allow_live_reload: true` opt-in.
6. **Bounded Memory & Virtualized UI**: Use `crossbeam_channel::bounded(4096)` for subprocess streams, cap line/carry buffers at `256 KiB`, bound UI `VecDeque` rings, and render large lists/logs with `ScrollArea::show_rows()`.
7. **`egui 0.38.1` API Conventions**:
   - Use `egui::Panel::left/right/top/bottom(...).show(ui, ...)` and `CentralPanel::default().show(ui, ...)` (not removed `SidePanel` / `TopBottomPanel`).
   - Use `egui::Id::unique("...")` for modal/area IDs and `.fade_in(false)` with opaque `Order::Foreground` windows over `Order::Middle` backdrops so modals render crisply on the first frame.
   - Use ASCII labels or custom `egui::Painter` vector shapes rather than obscure Unicode symbols (zero tofu boxes).
8. **Zero Copyrighted Game Files in Git**: Never commit `.png`, `.jpg`, `.dll`, `.exe`, `.asi`, `.rpf`, `.pack`, `.zip`, or `.7z` game/port binaries or assets into the repository.
9. **Zero Compiler Warnings**: Both `cargo check --bin GTA6HUST-Launcher` and `cargo test --bin GTA6HUST-Launcher` must pass with **0 errors and 0 warnings**.

---

## 7. License (`MITNC-1.0`)

This repository is licensed under the **MIT + NO CLAUDE License (`MITNC-1.0`)** (`SPDX-License-Identifier: LicenseRef-MITNC-1.0`). See [LICENSE](../LICENSE) for the full verbatim license text.

- **Source-Available Notice**: `MITNC-1.0` grants MIT-style permissive rights (use, copy, modify, merge, publish, distribute, sublicense, sell) to all individuals and entities **except** Excluded Parties (Anthropic, PBC, its affiliates, and its models/crawlers/services such as Claude, Claude Code, and ClaudeBot). Because of this field-of-use/party exclusion, `MITNC-1.0` is a **source-available** license and is not an OSI-approved open-source license.
- **Independent Standalone Software**: `GTA6HUST-Launcher` is an independent standalone utility program that communicates with local port files and executables strictly via standard OS process spawning and configuration files — it does not link against, embed, or derive from the GPL-3.0 Hustler port source code, nor does it contain any Rockstar Games, Take-Two Interactive, Microsoft, or NVIDIA binaries or assets.
