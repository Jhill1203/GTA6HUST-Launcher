# GTA6HUST Launcher

![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D4?style=flat-square)
![Rust](https://img.shields.io/badge/Rust-2024%20Edition%20%7C%20Pure%20Native-F24998?style=flat-square)
![GUI](https://img.shields.io/badge/GUI-eframe%200.38.1%20%2F%20egui%20Glow-22D3C5?style=flat-square)
![Zero WebView2](https://img.shields.io/badge/WebView2-0%20Processes-3DDC97?style=flat-square)
![License](https://img.shields.io/badge/license-MITNC--1.0%20(MIT%20%2B%20No%20Claude)-FFAD42?style=flat-square)

A **100% pure-native Rust GPU desktop launcher**, configuration studio, shader rebuild utility, multi-runner manager, and 6-layer mod manager for the **GTA6HUST (Hustler)** PC port — built with [`eframe`](https://github.com/emilk/egui) `0.38.1` / `egui 0.38.1` (`glow` OpenGL backend) with **zero WebView2, zero Chromium, zero Electron, and zero Node.js**.

> **Zero Game Files or Copyrighted Assets Included**
> This repository contains **only** source-available launcher code and an original procedural Vice-Noir `"VI"` icon (`assets/icon.ico`). No Rockstar Games, Take-Two Interactive, Microsoft, or NVIDIA binaries, textures, shaders, or copyrighted files are included. When running locally beside your own legal copy configured in `game-dir.txt`, the launcher reads `xbs_splash.png` and `xbs_logo_480.png` **strictly read-only** at runtime for its Launch Hub artwork (falling back cleanly to procedural Vice-Noir art when absent).

---

## Documentation Hub

| Guide | What You'll Find Inside |
|---|---|
| **[User Guide](docs/USER_GUIDE.md)** | Complete manual covering installation, Launch Hub, **Shader Rebuild Studio**, Runners Manager, Graphics Studio, Controls & Bindings Lab, 6-Layer Mod Manager, Diagnostics, Backups, and troubleshooting |
| **[Architecture Overview](docs/ARCHITECTURE.md)** | Pure-native `eframe`/`egui` design, Mermaid system & async RPC/repaint diagrams, 3-mode lossless INI patcher, atomic `MoveFileExW` I/O, race-free `LockMonitor`, zero-global-hook key capture, and verified runtime soak benchmarks |
| **[IPC & Event API Reference](docs/IPC_API.md)** | Exhaustive specification for all 9 internal command namespaces (`app:*`, `launch:*`, `shaders:*`, `graphics:*`, `controls:*`, `mods:*`, `runners:*`, `backups:*`, `logs:*`), `ErrorCode` catalog, and push events |
| **[Config & Mod Formats Reference](docs/CONFIG_AND_MOD_FORMATS.md)** | Deep technical spec for `settings.ini` (133 keys & `FlatWithSectionHints`), CRLF root `.txt` traps (`LARP_DLSS_PRESET=a`), `truekeys.ini` (25-section AST & `F13..F23` plumbing), `bindings.ini`, 17+ mod configs, `.vmod` spec, and `.disabled/` vs `.launcher\disabled-staging\` |
| **[Development & Contributor Guide](docs/DEVELOPMENT.md)** | Building from source on Windows (Rust + MSVC), running the isolated `%TEMP%` test suite, `--screenshot-view` native GPU visual QA workflow, module ownership map, and safety invariants |

---

## Highlights & Verified Native Runtime Footprint

Measured in a 24-second steady-state idle soak test against an isolated `%TEMP%` fixture on Windows x64:

| Metric | Previous WebView2 Build | Pure-Native Rust GPU (`eframe 0.38.1`) |
|---|---:|---:|
| **Process Count** | `7` (`1` host + `6` `msedgewebview2.exe`) | **`1` standalone `.exe` (`0` child / `0` WebView2)** |
| **Steady-State Idle CPU** | `0.30%–0.64%` (1-core) | **`0.30%` avg (`0.00%` on 6/10 intervals)** |
| **Private RAM (Flat / Zero Drift)** | `~255–289 MB` | **`120.0 MB`** (`0.0 MB` drift, **>53% less RAM**) |
| **Working Set RAM** | `~375–395 MB` | **`97.0 MB`** (`0.0 MB` drift, **~4× less WS**) |
| **OS Handles / Threads** | `3,337+` / `181–206` | **`401` / `20`** (**8.3× fewer handles · 9.5× fewer threads**) |
| **Clean Shutdown** | `21–22 ms` | **`95 ms` (`ExitCode = 0`, `0` orphans)** |

---

## Feature Matrix

| Module | Key Capabilities |
|---|---|
| **Launch Hub (`Home`)** | Direct `bin\larp.exe -skipToIIS` launch with full `PLAY.cmd` parity, Series X (`data\`) vs Series S (`data-series-s\`) save/config isolation, atomic `saves.new → saves` copy, kernel `FILE_FLAG_DELETE_ON_CLOSE` playing lock, Launch Modes (**Standard**, **No Native Mods `LARP_NO_MODS=1`**, **Full Vanilla Bypass** with `.launcher\crash-recovery.json` auto-restore), zero-mutation Safe Mode KBM (`LARP_MNK_BINDINGS`), 6-chip Preflight Health Strip (1-click `vise.ini` `frame_gen_compat = safe` & `%TEMP%` NGX crash marker fixes), Quick Launch overrides, and collapsible virtualized ANSI Live Console |
| **Shader Rebuild Studio** | Dedicated modal accessible from Launch Hub, Graphics Studio, and Diagnostics: live `render.pack` / `render.pack.txt` / `shaders.rpf` / PSO & DirectStorage cache telemetry, **Incremental / Resume Rebuild**, **Clean Full Rebuild** (with automatic `render.pack.bak` backup & auto-restore on cancel/error, preserving `cache\dstorage\`), **Clear PSO Pipeline Cache Only** (driver-update stutter fix), `SHADER_THREADS` slider, live cancellable progress bar, and virtualized ANSI output |
| **Runners Manager (`Runners`)** | Built-in Hustler parity profile + shallow read-only auto-discovery of sibling/`%LOCALAPPDATA%` Hustler, VODKA, and LarpCity/`larp` builds + custom `.exe`/`.cmd`/`.bat`/`.ps1` profiles, safe `RunnerLocal` & `MinimalPlusOverrides` isolation by default, on-demand SHA-256 inspection, and interactive `.cmd` console detection |
| **Graphics Studio (`Graphics`)** | Full 133-key `settings.ini` coverage across 6 tabs (`53` `[picture]` + `80` `[untested]`) + 24 curated `LARP_*` env overrides, lossless `FlatWithSectionHints` patcher (eliminating `shadow_soft_shadows` section shadowing), F10 apply-timing badges, DLSS/RR/FG/Reflex/Frame Warp guardrails, user presets, and diff review |
| **Controls & Bindings Lab (`Controls`)** | 3-way KBM arbitration (**TrueKeys** vs **Hustler `bindings.ini`** vs **VISE `vise-mnk.asi`**), 2-tier lossless `truekeys.ini` editor (**Simple Mode** with 77 atomic `F13..F23`-safe descriptors + **Expert Mode** 25-section AST), zero-global-hook HWND-only **Key Capture Modal** + on-demand XInput polling, 4-dialect key formatter, DualSense settings + lightbar picker, 6 editable mod hotkey configs, context-aware conflict matrix, and opt-in Live-Reload Controls |
| **Mod Manager & Installer (`Mods`)** | 6-layer discovery & multi-layer bundle grouping, drag-and-drop transactional installer for `.vmod`, `.zip`, `.7z`, loose files & folders, pure-Rust `pelite` PE64 classification, SHA-256 collision preview & atomic rollback, `.disabled\` vs `.launcher\disabled-staging\` quarantine (recursive `stream/` & `textures/`), read-only `<game>` manifest protection, per-mod config editor (17+ files), NUL-sanitized `vise.log` health badges, and 156-file **VISE Core Integrity Doctor** |
| **Diagnostics, Backups & Setup (`Diagnostics`)** | Virtualized ANSI Log Inspector (stripping embedded `\x00` NUL bytes from `vise.log`), diagnostic ZIP bundle export, Backup Vault (auto, manual, baseline, mod snapshot, and read-only legacy `truekeys.ini.before-w4.bak`) with unified diff & atomic restore, plus license-confirmed Setup/Repair Wizard |

---

## Quick Start

### End Users (Prebuilt Release)
1. Download `GTA6HUST-Launcher.exe` from [Releases](https://github.com/Jhill1203/GTA6HUST-Launcher/releases).
2. Drop it into your GTA6HUST port root beside `PLAY.cmd` and run it.
3. Follow the [User Guide](docs/USER_GUIDE.md) for setup, graphics tuning, shader rebuilds, controls, and mod management.

### Building from Source (Windows 10/11 x64)
Requires **Rust `1.95+`** (`x86_64-pc-windows-msvc`) and **Visual Studio 2022 C++ Build Tools** (zero Node.js / zero WebView2):

```powershell
# Run full isolated %TEMP% test suite
cargo test --bin GTA6HUST-Launcher

# Build standalone release binary -> target\release\GTA6HUST-Launcher.exe
cargo build --release
```

See [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) for CLI flags (`--root`, `--screenshot-view`, `--screenshot-size`, `--screenshot-state`, `--screenshot-out`), module architecture, and contributor invariants.

---

## License

Licensed under the **MIT + NO CLAUDE License (`MITNC-1.0`)** (`SPDX-License-Identifier: LicenseRef-MITNC-1.0`). See [LICENSE](LICENSE) for the complete license text.

> **Source-Available License Notice:** `MITNC-1.0` grants MIT-style permissive rights to everyone **except** Anthropic, PBC, its affiliates, and its models/crawlers/services (including Claude, Claude Code, and ClaudeBot). Because of this party exclusion, `MITNC-1.0` is a source-available license rather than an OSI-approved open-source license.
>
> `GTA6HUST-Launcher` is an independent standalone utility program (separate from the GPL-3.0 Hustler port) and is not affiliated with or endorsed by Rockstar Games, Take-Two Interactive, Microsoft, or NVIDIA.
