# Development & Contributor Guide (`v1.2.0`)

This guide covers building **GTA6HUST Launcher `v1.2.0`** from source on **Windows 10/11 x64** *(plus current status of the incomplete Linux x86_64 port)*, packaging the pure-native Windows Setup `.exe` and WiX v4 `.msi` installers, running the isolated test suites, using the native GPU visual QA screenshot harness, navigating the module map, and upholding the project's safety, accessibility, and memory invariants.

> **Linux Port Status (`v1.2.0`):** **Windows 10/11 x64** is the complete, verified release target for `v1.2.0`. Linux (`x86_64-unknown-linux-gnu`) support is currently **incomplete / work-in-progress** (early cross-platform scaffolding is checked in, deferred for a future release).

---

## Table of Contents

1. [Prerequisites (Windows & Linux)](#1-prerequisites-windows--linux)
2. [Building & Running from Source](#2-building--running-from-source)
3. [Building Windows Per-User Installers (`.exe` & `.msi`) & CI Pipeline](#3-building-windows-per-user-installers-exe--msi--ci-pipeline)
4. [Running the Isolated Test Suites](#4-running-the-isolated-test-suites)
5. [CLI Flags & Native GPU Visual QA Workflow](#5-cli-flags--native-gpu-visual-qa-workflow)
6. [Repository & Module Ownership Map](#6-repository--module-ownership-map)
7. [Mandatory Engineering, Security, A11y & RAM Invariants](#7-mandatory-engineering-security-a11y--ram-invariants)
8. [License (`MITNC-1.0`)](#8-license-mitnc-10)

---

## 1. Prerequisites (Windows & Linux)

GTA6HUST Launcher is **100% pure Rust** — there is **no Node.js, no npm, no WebView2 SDK, and no browser build step**.

### Windows 10/11 x64 (`x86_64-pc-windows-msvc`)
- **Rust Toolchain**: Rust `1.95+` (Rust **2024 edition**) via [rustup](https://rustup.rs/).
- **C++ Build Tools**: Visual Studio 2022 Build Tools (*Desktop development with C++* + Windows 10/11 SDK) for MSVC linking and `winresource` icon embedding.
- **OpenGL 3.2+ GPU Driver**: Used by `eframe`'s `glow` backend.
- **Optional (for `.msi` packaging)**: WiX Toolset v4 (`dotnet tool install --global wix`).

### Linux x86_64 (`x86_64-unknown-linux-gnu` — Incomplete / WIP)
> **Work-in-Progress:** Linux compilation scaffolding exists in the repository, but end-to-end Linux testing and packaging are incomplete and deferred past `v1.2.0`.
- **Rust Toolchain**: Rust `1.95+` (`x86_64-unknown-linux-gnu`).
- **System Libraries** (Debian/Ubuntu example):
  ```bash
  sudo apt-get install -y build-essential pkg-config libgtk-3-dev libxcb-render0-dev \
      libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev \
      libatk1.0-dev curl
  ```
- **Runtime Tools**: `curl` (for strict TLS 1.2/1.3 HTTPS transport), `xdg-open`, and optionally `xrandr`/`wlr-randr` + `umu-run`/Steam Proton/`wine` for running Windows `.exe` GTA VI runners.

---

## 2. Building & Running from Source

### Windows (PowerShell 5.1+)
```powershell
# Type-check with zero warnings
cargo check --bin GTA6HUST-Launcher

# Run the full isolated %TEMP% test suite
cargo test --bin GTA6HUST-Launcher

# Build optimized standalone release binary -> target\release\GTA6HUST-Launcher.exe (~10.94 MB)
cargo build --release
```

### Linux (Bash — Incomplete / WIP)
> Experimental / incomplete in `v1.2.0`; not yet verified for end-user release.
```bash
# Type-check & test natively on Linux
cargo check --bin GTA6HUST-Launcher
cargo test --bin GTA6HUST-Launcher

# Build standalone Linux release binary -> target/release/GTA6HUST-Launcher
cargo build --release --bin GTA6HUST-Launcher
```

### Cross-Check Linux Target from Windows (Compile Verification)
```powershell
rustup target add x86_64-unknown-linux-gnu
cargo check --target x86_64-unknown-linux-gnu --bin GTA6HUST-Launcher
```

### Running Against a Sandbox / Port Folder
Always pass `--root <dir>` during development so you never mutate a live port installation:
```powershell
.\target\release\GTA6HUST-Launcher.exe --root "$env:TEMP\gta6hust-dev-sandbox"
```

### Optimized Release Profile (`Cargo.toml`)
```toml
[profile.release]
lto = "fat"
codegen-units = 1
strip = "symbols"
opt-level = "s"
panic = "abort"
```
`src/main.rs` sets `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` so debug builds attach a console window while release builds launch cleanly without a console flash.

---

## 3. Building Windows Per-User Installers (`.exe` & `.msi`) & CI Pipeline

The `installer/` directory contains both per-user (zero-UAC) Windows packaging targets:

1. **Pure-Native Rust Setup Wizard (`installer/Cargo.toml`)**:
   - Embeds `GTA6HUST-Launcher.exe` (via `GTA6HUST_PAYLOAD_EXE`) and the verbatim `MITNC-1.0` `LICENSE`, compiles with an `asInvoker` manifest, provides a Vice-Noir GPU wizard + COM `IShellLinkW` shortcuts + HKCU *Installed Apps* uninstaller, and supports `--silent` / `/S`, `--install-dir` / `/D=`, `--uninstall`, and `--payload`.
2. **WiX v4 Per-User MSI (`installer/wix/GTA6HUST-Launcher.wxs` & `License.rtf`)**:
   - Produces `GTA6HUST-Launcher-<Version>-x64.msi` (`InstallScope="perUser"`, zero admin prompt).

### One-Command Installer Build Script (`installer/build-installers.ps1`)
```powershell
# Builds release launcher + Setup EXE + WiX v4 MSI (skips MSI gracefully if wix.exe absent unless -RequireWix)
powershell -NoProfile -ExecutionPolicy Bypass -File installer\build-installers.ps1 -Version 1.2.0

# Run installer unit & CLI integration tests (15/15 isolated in %TEMP%)
cargo test --manifest-path installer\Cargo.toml
```

### GitHub Actions CI (`.github/workflows/build-release.yml`)
- **`build-windows`**: Primary verified job — runs `cargo check`, `cargo test`, `cargo build --release`, `installer/Cargo.toml` tests, and `installer/build-installers.ps1 -RequireWix` to emit portable `.exe`, `-Setup.exe`, and `-x64.msi`.
- **`build-linux` *(WIP / non-blocking)***: Experimental Linux check/test job (`continue-on-error: true` while the Linux port remains incomplete and deferred past `v1.2.0`).
- **`release`**: Manual `workflow_dispatch` fallback (curated `v1.2.0` Windows releases are published directly without CI tag-push overwrites).

---

## 4. Running the Isolated Test Suites

```powershell
# Full launcher test suite
cargo test --bin GTA6HUST-Launcher

# Targeted subsystem runs
cargo test --bin GTA6HUST-Launcher core::
cargo test --bin GTA6HUST-Launcher services::launcher
cargo test --bin GTA6HUST-Launcher services::shaders
cargo test --bin GTA6HUST-Launcher services::monitors
cargo test --bin GTA6HUST-Launcher services::graphics
cargo test --bin GTA6HUST-Launcher services::controls
cargo test --bin GTA6HUST-Launcher services::mods
cargo test --bin GTA6HUST-Launcher services::runners
cargo test --bin GTA6HUST-Launcher services::saves
cargo test --bin GTA6HUST-Launcher services::portwatch
cargo test --bin GTA6HUST-Launcher services::settings
cargo test --bin GTA6HUST-Launcher services::accessibility
cargo test --bin GTA6HUST-Launcher services::logs

# Windows per-user Setup EXE installer test suite
cargo test --manifest-path installer\Cargo.toml
```

### Test Isolation Rules
1. **Ephemeral `%TEMP%` Fixtures Only**: All tests use `tempfile::TempDir` and `AppContext::new_for_test(root)` (`EventEmitter::noop()`, zero GPU/window dependency).
2. **Automatic `%LOCALAPPDATA%` Isolation**: `services::runners::discovery::is_under_temp_dir()` disables system runner scans whenever `paths.root()` resides inside `%TEMP%` / `/tmp`.
3. **Simulated Locks & In-Memory Fixtures**: `ctx.locks.set_test_locked(...)` tests `423 LOCKED` paths; `build_minimal_pe64()` synthesizes valid PE64 images in memory; offline gates (`mod_online_update_checks = false`) and SSRF/URL validators test with zero live network dependency.
4. **Never Spawn Real Port Binaries**: Tests must NEVER run real `PLAY.cmd`, `larp.exe`, `hustler.exe`, or `shadermaker.exe` against a real GTA6HUST installation.

---

## 5. CLI Flags & Native GPU Visual QA Workflow

The launcher ships with a built-in native GPU screenshot harness (`src/main.rs` + `LauncherApp::handle_screenshot_qa`) that renders real OpenGL frames, waits for active-view hydration plus 6 layout settle frames, saves a lossless RGBA8 PNG, and exits cleanly (`ExitCode = 0`). Background schedulers (`LockMonitor`, `PortWatchScheduler`) are disabled automatically during screenshot capture.

### Supported CLI Flags

| Flag | Values / Default | Purpose |
|---|---|---|
| `--root <dir>` / `--root=<dir>` | Path (default: auto-detected port root) | Override target GTA6HUST root directory |
| `--screenshot-view=<route>` | `home`, `runners`, `graphics`, `controls`, `mods`, `saves`, `portwatch`, `diagnostics`, `settings` | Capture a single native GPU screenshot of any of the 9 views and exit |
| `--screenshot-size=<WxH>` | `640x480`..`3840x2160` (default `1280x800`) | Logical viewport dimensions (e.g. `1280x800`, `1920x1080`, `2560x1080`, `3440x1440`) |
| `--screenshot-state=<state>` | `diff_confirm`, `safe_launch`, `setup_wizard`, `console_open`, `key_capture`, `mod_install`, `shader_rebuild`, `monitors`, `engine_rt`, `ultrawide`, `hud`, `how_to_use`, `download_runner`, `scan_permission`, `accessibility`, `accessibility_deuteranopia`, `accessibility_high_contrast` | Deterministically open a specific tab, modal, or visual state before capture |
| `--screenshot-out=<path.png>` | Path (default `%TEMP%\gta6hust-<view>.png`) | Destination PNG file path |

### Example Visual QA Commands

```powershell
$exe = ".\target\release\GTA6HUST-Launcher.exe"
$sandbox = "$env:TEMP\gta6hust-qa"

# Core & new v1.2.0 views
& $exe --root $sandbox --screenshot-view=home --screenshot-size=1280x800 --screenshot-out="$sandbox\home.png"
& $exe --root $sandbox --screenshot-view=saves --screenshot-size=1280x800 --screenshot-out="$sandbox\saves.png"
& $exe --root $sandbox --screenshot-view=portwatch --screenshot-size=1280x800 --screenshot-out="$sandbox\portwatch.png"
& $exe --root $sandbox --screenshot-view=settings --screenshot-size=1280x800 --screenshot-out="$sandbox\settings.png"

# Deterministic v1.2.0 states & ultrawide / accessibility verification
& $exe --root $sandbox --screenshot-view=graphics --screenshot-state=monitors --screenshot-out="$sandbox\gfx_monitors.png"
& $exe --root $sandbox --screenshot-view=graphics --screenshot-state=engine_rt --screenshot-out="$sandbox\gfx_engine_rt.png"
& $exe --root $sandbox --screenshot-view=graphics --screenshot-state=ultrawide --screenshot-size=2560x1080 --screenshot-out="$sandbox\gfx_ultrawide.png"
& $exe --root $sandbox --screenshot-view=graphics --screenshot-state=hud --screenshot-out="$sandbox\gfx_hud.png"
& $exe --root $sandbox --screenshot-view=mods --screenshot-state=how_to_use --screenshot-out="$sandbox\mods_guides.png"
& $exe --root $sandbox --screenshot-view=runners --screenshot-state=download_runner --screenshot-out="$sandbox\runners_dl.png"
& $exe --root $sandbox --screenshot-view=settings --screenshot-state=scan_permission --screenshot-out="$sandbox\settings_scan.png"
& $exe --root $sandbox --screenshot-view=settings --screenshot-state=accessibility_deuteranopia --screenshot-out="$sandbox\a11y_deutan.png"
& $exe --root $sandbox --screenshot-view=settings --screenshot-state=accessibility_high_contrast --screenshot-out="$sandbox\a11y_hc.png"
```

---

## 6. Repository & Module Ownership Map

```text
launcher/
├── Cargo.toml                         # Pure-native Rust deps (eframe 0.38 w/ accesskit, Win32 + Linux targets, fat-LTO release profile)
├── Cargo.lock                         # Pinned dependency lockfile
├── build.rs                           # Windows icon/version embedding + BUILD_GIT_SHA/BUILD_DATE_UTC/LAUNCHER_TARGET_TRIPLE
├── LICENSE                            # MIT + NO CLAUDE License (MITNC-1.0)
├── README.md                          # Project landing page & documentation hub
├── .github/workflows/
│   └── build-release.yml              # Cross-platform Windows (EXE+Setup+MSI) & Linux tar.gz CI/Release workflow
├── assets/
│   └── icon.ico                       # Original procedural 5-size Vice-Noir "VI" app icon (0 game assets)
├── installer/
│   ├── Cargo.toml & src/              # Pure-native per-user Windows Setup EXE & Uninstaller (zero UAC, 15 tests)
│   ├── wix/                           # WiX v4 per-user MSI manifest (GTA6HUST-Launcher.wxs + License.rtf)
│   └── build-installers.ps1           # Unified Setup EXE + WiX v4 MSI build script
├── docs/
│   ├── ARCHITECTURE.md                # Pure-native cross-platform architecture, diagrams & v1.2.0 RAM benchmarks
│   ├── USER_GUIDE.md                  # End-user manual for all 9 views, modals & Linux/Windows setup
│   ├── IPC_API.md                     # Complete 14-namespace internal command, error & push event reference
│   ├── CONFIG_AND_MOD_FORMATS.md      # File formats, 138-key settings.ini, saves, themes & .vmod specs
│   └── DEVELOPMENT.md                 # This guide
└── src/
    ├── main.rs                        # CLI parsing, crash-recovery reconciliation, eframe startup
    ├── core/
    │   ├── paths.rs                   # LauncherPaths, ConsoleTier, .larp-root, hard write-guards
    │   ├── ini_patch.rs               # 3-mode lossless INI patcher, Luau table patcher, CRLF root txt
    │   ├── config_io.rs               # PathLocks mutex, WritePolicy, MoveFileExW/rename atomic replace, NUL sanitizer
    │   ├── locks.rs                   # LockMonitor (adaptive 2000/500ms, Win32/Linux flock), GameLockGuard, crash recovery
    │   ├── backup.rs                  # Backup Vault (auto/manual/baseline/snapshot/legacy) + backups:* IPC
    │   ├── prefs.rs                   # LauncherPrefs, EntitlementPrefs, AccessibilityPrefs (.launcher/launcher-prefs.json)
    │   ├── http_client.rs             # Hardened TLS 1.2/1.3 WinHTTP / curl transport, SSL revocation, SSRF & redirect guard
    │   ├── downloader.rs              # SystemNetProfile (CPU+RAM 1..=8 threads), Range chunked .part, SHA-256, Condvar progress
    │   └── linux_compat.rs            # Native Linux POSIX/X11/Wayland/curl/flock/statvfs/Proton/Wine compat layer
    ├── host/
    │   ├── window.rs                  # Dynamic Win32 DWM titlebar, DPI clamp, Win11 fonts, RGB8 cover loader, soft WS trim
    │   ├── key_capture.rs             # Zero-global-hook HWND subclass + on-demand XInput polling
    │   └── gamepad_nav.rs             # Opt-in foreground-only XInput controller UI navigation (0% CPU when OFF)
    ├── ipc/
    │   ├── protocol.rs                # ErrorCode, ApiError, ApiResult, HostEvent, EventEmitter
    │   └── dispatch.rs                # AppContext, 14-namespace router, app:* commands
    ├── services/
    │   ├── launcher/                  # launch:* (preflight.rs, runner.rs, setup.rs, entitlements)
    │   ├── shaders/                   # shaders:* (telemetry, Job/PGID cancellable rebuild, PSO cleaner)
    │   ├── monitors/                  # monitors:* (topology enumeration, WM_WINDOWPOSCHANGED snap, live swap)
    │   ├── graphics/                  # graphics:* (138-key schema.rs, 5-way presets.rs, mod.rs)
    │   ├── controls/                  # controls:* (truekeys.rs, bindings.rs, mod_hotkeys.rs, conflicts.rs, vk_map.rs)
    │   ├── mods/                      # mods:* (discovery, installer, toggle, vmod, pe_inspect, mod_configs, health, registry, updates, usage_guides)
    │   ├── runners/                   # runners:* (discovery.rs, download.rs, store.rs, mod.rs)
    │   ├── saves/                     # saves:* (mod.rs binary manifest & ZIP vault, junction.rs NTFS junction / POSIX symlink)
    │   ├── portwatch/                 # portwatch:* (mod.rs ETag feed & diff engine, scheduler.rs 0%-idle Condvar scheduler)
    │   ├── settings/                  # settings:* (mod.rs, discord_rpc.rs, finder.rs, updater.rs)
    │   ├── accessibility.rs           # accessibility:* (WCAG/CVD prefs persistence & clamping)
    │   └── logs.rs                    # logs:* (2 MiB bounded corpus, NUL-sanitized tail, live tailer, diag ZIP)
    └── native_ui/
        ├── mod.rs                     # LauncherApp (eframe::App), 9-route left rail, console drawer, toasts, screenshot QA
        ├── bridge.rs                  # Non-blocking 4-thread RpcClient
        ├── state.rs                   # SharedAppState, Route (9), DirtyDraft, NavBadgeCounts, modal states
        ├── theme.rs                   # Lock-free 24-slot ThemePalette, 5 built-ins + custom JSON loader
        ├── accessibility.rs           # Okabe-Ito/Tritanopia/Achromatopsia CVD transforms, WCAG AAA boost, AccessKit helpers
        ├── widgets.rs                 # Reusable GPU widgets, sunset CTA, vector icons, semantic badges, cropped cover painter
        ├── ansi.rs                    # Safe ANSI SGR + NUL-strip + CVD daltonization LayoutJob renderer
        ├── views/                     # home.rs, runners.rs, graphics.rs, controls.rs, mods.rs, saves.rs, portwatch.rs, diagnostics.rs, settings.rs
        └── modals/                    # diff_confirm.rs, license_setup.rs, key_capture.rs, mod_install.rs, shader_rebuild.rs, monitor_map.rs, download_runner.rs, how_to_use.rs, scan_permission.rs
```

---

## 7. Mandatory Engineering, Security, A11y & RAM Invariants

Contributions and modifications MUST preserve every invariant below:

1. **Zero WebView / Browser Dependencies**: Never add `wry`, `tao`, `webview2-com`, `chromium`, or `rust-embed` UI bundles. Verify with `cargo tree --edges normal`.
2. **Zero Global Hooks & Zero Idle Polling**: Never call `SetWindowsHookEx` or `RIDEV_INPUTSINK`. Never call `ctx.request_repaint()` unconditionally inside `ui()`. Background threads (PortWatch scheduler, Discord RPC, downloader progress) must park on `Condvar` or stay unspawned (`0%` idle CPU) when disabled.
3. **Hard Read-Only `<game-dir>` & Zero-Touch Paths**: Every write, extraction, rename, junction, or delete MUST pass `ctx.paths.assert_writable_launcher_target()` (`assert_not_inside_game_dir()`). Never mutate `<game-dir>`, `PLAY.cmd`, `source\`, `backups\`, `bin\.backup\`, or `.vise-install-manifest.json`.
4. **Hard Offline Gates & Defense-in-Depth Networking**:
   - All outbound HTTP MUST flow through `core::http_client` (TLS 1.2/1.3, SSL revocation, manual `<= 5`-hop redirect validation, DNS-resolved SSRF IP blocking).
   - Respect `mod_online_update_checks == false`, `portwatch_enabled == false`, and `auto_update_enabled == false` with **ZERO outbound sockets**.
   - Local drive scanning MUST require explicit `permission_granted: true` from the Permission Confirmation Dialog.
   - Downloads MUST verify SHA-256 fail-closed (delete `.part` on mismatch) and enforce zip-slip / zip-bomb / symlink caps.
5. **Strict `423 LOCKED` During Active Sessions**: Never write `settings.ini`, root `.txt` files, saves, runners, shader packs, self-updates, or restart-only mod configs while `ctx.locks.is_game_running()` is true. Only `WritePolicy::internal_state` (Accessibility, Themes, PortWatch cache) and opt-in `allow_live_reload: true` control/mod configs may write while running.
6. **Keep Accessibility & RAM Discipline Intact**:
   - Keep `eframe`'s `accesskit` feature enabled on both Windows and Linux; never strip screen-reader roles.
   - Implement `LauncherView::on_leave` buffer shrinking on views holding large caches/logs; keep `ScrollArea::show_rows()` virtualized and buffers bounded (`256 KiB` carry cap, `4096` channel bound).
   - Respect `AccessibilityPrefs` (`reduced_motion`, `semantic_symbols`, `strong_focus_rings`, `relaxed_spacing`, and lock-free `theme::*()` color accessors instead of hardcoded RGB constants).
7. **`egui 0.38.1` API Conventions**: Use `egui::Panel::left/right/top/bottom(...).show(ui, ...)`, `CentralPanel::default().show(ui, ...)`, `egui::Id::unique("...")`, `.fade_in(false)` modals, and ASCII or `egui::Painter` vector shapes (zero tofu boxes).
8. **Zero Copyrighted Game Files in Git & Zero Compiler Warnings**: Never commit game/port binaries or assets; `cargo check` and `cargo test` must pass with **0 errors and 0 warnings** on both Windows and Linux targets.

---

## 8. License (`MITNC-1.0`)

This repository is licensed under the **MIT + NO CLAUDE License (`MITNC-1.0`)** (`SPDX-License-Identifier: LicenseRef-MITNC-1.0`). See [LICENSE](../LICENSE) for the full verbatim license text.

- **Source-Available Notice**: `MITNC-1.0` grants MIT-style permissive rights (use, copy, modify, merge, publish, distribute, sublicense, sell) to all individuals and entities **except** Excluded Parties (Anthropic, PBC, its affiliates, and its models/crawlers/services such as Claude, Claude Code, and ClaudeBot). Because of this party exclusion, `MITNC-1.0` is a **source-available** license and is not an OSI-approved open-source license.
- **Independent Standalone Software**: `GTA6HUST-Launcher` is an independent standalone utility program that communicates with local port files and executables strictly via standard OS process spawning and configuration files — it does not link against, embed, or derive from the GPL-3.0 Hustler port source code, nor does it contain any Rockstar Games, Take-Two Interactive, Microsoft, or NVIDIA binaries or assets.
