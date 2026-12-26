# GTA6HUST Launcher `v1.2.0`

![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64%20(Linux%20WIP)-0078D4?style=flat-square)
![Rust](https://img.shields.io/badge/Rust-2024%20Edition%20%7C%20Pure%20Native-F24998?style=flat-square)
![GUI](https://img.shields.io/badge/GUI-eframe%200.38.1%20%2F%20egui%20Glow%20%2B%20AccessKit-22D3C5?style=flat-square)
![Zero WebView2](https://img.shields.io/badge/WebView2-0%20Processes%20%7C%2010.94%20MB%20EXE-3DDC97?style=flat-square)
![License](https://img.shields.io/badge/license-MITNC--1.0%20(MIT%20%2B%20No%20Claude)-FFAD42?style=flat-square)

A **100% pure-native Rust GPU desktop launcher**, 138-key graphics & ultrawide/HUD studio, shader rebuild utility, multi-runner manager & downloader, 6-layer mod manager, atomic save vault, PortWatch VI live tracker, and WCAG accessibility companion for the **GTA6HUST (Hustler)** PC port on **Windows 10/11 x64** — built with [`eframe`](https://github.com/emilk/egui) `0.38.1` / `egui 0.38.1` (`glow` OpenGL + `accesskit`) with **zero WebView2, zero Chromium, zero Electron, and zero Node.js**.

> **Platform Status (`v1.2.0`):**
> - **Windows 10/11 x64 (`x86_64-pc-windows-msvc`)**: **Complete & verified release target** (portable `.exe`, per-user Setup `.exe`, and per-user WiX v4 `.msi`).
> - **Linux (`x86_64-unknown-linux-gnu`)**: **Incomplete / Work-in-Progress.** Initial cross-platform scaffolding (`core::linux_compat`, X11/Wayland/Proton plumbing) is present in the repository, but Linux support is **unfinished, unverified end-to-end, and deferred to a future release** — no prebuilt Linux binary is included in `v1.2.0`.

> **Zero Game Files or Copyrighted Assets Included**
> This repository contains **only** source-available launcher & installer code and an original procedural Vice-Noir `"VI"` icon (`assets/icon.ico`). No Rockstar Games, Take-Two Interactive, Microsoft, or NVIDIA binaries, textures, shaders, or copyrighted files are included. When running locally beside your own legal copy configured in `game-dir.txt`, the launcher reads `xbs_splash.png` and `xbs_logo_480.png` **strictly read-only** at runtime for its Launch Hub artwork (falling back cleanly to procedural Vice-Noir art when absent).

---

## Documentation Hub

| Guide | What You'll Find Inside |
|---|---|
| **[User Guide](docs/USER_GUIDE.md)** | Complete `v1.2.0` manual covering Windows Setup `.exe`/`.msi` & Linux installation, Launch Hub & Multi-Monitor Swap, **Shader Rebuild Studio**, Runners & Secure Downloader, 138-key **Graphics Studio** (10-section Engine Quality & RT, 5-way hardware presets, Ultrawide & In-Game HUD/Safezone/FOV, Ultimate Edition toggles), Controls Lab, Mod Manager (Online Updates + 32+ How-to-Use Guides), **Saves Manager**, **PortWatch VI**, Diagnostics, and **Settings + Accessibility Suite** |
| **[Architecture Overview](docs/ARCHITECTURE.md)** | Cross-platform Windows + Linux pure-native `eframe`/`egui` design, Mermaid 14-namespace topology & async RPC diagrams, hardened TLS 1.2/1.3 SSRF-safe `core::http_client` + dynamic `1..=8` thread `core::downloader`, lock-free 24-slot `ThemePalette` + Accessibility CVD/WCAG pipeline, zero-crate Discord RPC, NTFS Junctions, and verified **`v1.2.0` RAM & binary benchmarks** |
| **[IPC & Event API Reference](docs/IPC_API.md)** | Exhaustive specification for all **14 internal command namespaces** (`app:*`, `launch:*`, `shaders:*`, `monitors:*`, `graphics:*`, `controls:*`, `mods:*`, `runners:*`, `saves:*`, `portwatch:*`, `settings:*`, `accessibility:*`, `backups:*`, `logs:*`), `ErrorCode` catalog, and all push events |
| **[Config & Mod Formats Reference](docs/CONFIG_AND_MOD_FORMATS.md)** | Deep technical spec for the **138-key `settings.ini`** (incl. 5 Tier 2 Ultrawide/HUD/Safezone/FOV keys & `FlatWithSectionHints`), CRLF root `.txt` traps (`LARP_DLSS_PRESET=a`), `LARP_OWNED`, `truekeys.ini` (25-section AST & `F13..F23` plumbing), `bindings.ini`, 19+ mod configs (incl. `uw-options.ini` & `HUD169.ini`), `.vmod` spec, `save-backup-meta.json`, custom `.launcher\themes\*.json`, and `LauncherPrefs` |
| **[Development & Contributor Guide](docs/DEVELOPMENT.md)** | Building from source on **Windows** and **Linux**, building the per-user Setup `.exe` & WiX v4 `.msi` installers, CI/release workflow, running isolated test suites, `--screenshot-view` / `--screenshot-state` native GPU QA harness, module ownership map, and security/a11y/RAM invariants |

---

## Verified `v1.2.0` Footprint & Runtime Benchmarks

Measured on Windows x64 in an identical sandbox with cover art & active configs (with `accesskit` screen-reader support enabled):

| Metric | Previous WebView2 Build | `v1.1.0` Pure-Native Rust | **`v1.2.0` Pure-Native Rust (Optimized)** |
|---|---:|---:|---:|
| **Process Count** | `7` (`1` host + `6` `msedgewebview2.exe`) | `1` standalone `.exe` | **`1` standalone binary (`0` child / `0` WebView2)** |
| **Release Binary Size** | *(WebView2 external)* | `17.23 MB` | **`10.94 MB` (`-36.5%`, all 9 views + AccessKit)** |
| **Steady Idle Private RAM** | `~255–289 MB` | `130.52 MB` | **`118.45 MB` (`-12.07 MB / -9.2%`, `-0.04 MB` 24s drift)** |
| **Steady Idle Working Set** | `~375–395 MB` | `97.56 MB` | **`14.33–16.85 MB` (`-82.7%` to `-85.3%`)** |
| **Steady-State Idle CPU** | `0.30%–0.64%` | `0.30%` avg | **`0.25%` avg (`0.00%` on 9/12 samples; `0` idle polling threads)** |

---

## Feature Matrix (All 9 Views + Modals)

| Module | Key Capabilities (`v1.2.0`) |
|---|---|
| **Launch Hub (`Home`)** | Direct `PLAY.cmd`-parity launch (Windows + Linux `umu-run`/Proton/Wine), Series X/S isolation, **Target Display selector & live Swap Monitor** (`WM_WINDOWPOSCHANGED` auto-snap), **Quick Graphics Preset strip** (Series S / X / PS5 / PS5 Pro / Custom), **Ultimate Edition (`LARP_OWNED`) toggle**, Standard / `LARP_NO_MODS=1` / Full Vanilla Bypass (with `.launcher\crash-recovery.json`), zero-mutation Safe Mode KBM (`LARP_MNK_BINDINGS`), 6-chip Preflight Health Strip, and collapsible virtualized ANSI Live Console |
| **Shader Rebuild Studio** | Live `render.pack` / `render.pack.txt` / `shaders.rpf` / PSO & DirectStorage telemetry, **Incremental / Resume**, **Clean Full Rebuild** (with `render.pack.bak` auto-restore on cancel/error, preserving `cache\dstorage\`), **Clear PSO Cache Only**, `SHADER_THREADS` slider, and Job Object / POSIX PGID cancellable progress |
| **Runners Manager (`Runners`)** | Built-in Hustler parity + shallow disk discovery (Hustler, VODKA, LarpCity/`larp`) + custom `.exe`/`.cmd`/`.ps1`/`.sh`/ELF profiles, `RunnerLocal` isolation, on-demand SHA-256 inspect, plus **Secure System-Aware Runner Downloader** (8 verified repos + custom HTTPS, dynamic `1..=8` CPU/RAM Range threads, fail-closed SHA-256) |
| **Graphics Studio (`Graphics`)** | **138-key `settings.ini`** across 6 tabs — **10-section Engine Quality & RT (`[untested]`)** with quick-filter pills, **`Default (<Effective Value>)`** labels, **5-way Hardware & Custom Presets** (Series S, Series X, PS5, PS5 Pro, Custom), **Interactive Monitor Topology Map**, **Ultrawide, Aspect Ratio & Framing** (`21:9`/`32:9`/custom `WxH`, `Match Monitor`, `loading_art`, legacy DLL conflict alerts), **Native In-Game HUD, Safezone (`0.10–0.93` + live preview) & FOV Scale**, Ultimate Edition entitlements, F10 timing badges, and DLSS/RR/FG/Frame Warp guardrails |
| **Controls Lab (`Controls`)** | 3-way KBM arbitration (**TrueKeys** vs **Hustler `bindings.ini`** vs **VISE `vise-mnk.asi`**), 2-tier lossless `truekeys.ini` editor (77 atomic `F13..F23`-safe Simple descriptors + 25-section Expert AST w/ lazy action autocomplete), zero-global-hook HWND **Key Capture Modal** + on-demand XInput, DualSense settings + lightbar picker, 6 mod hotkey configs, conflict matrix, and opt-in Live-Reload Controls |
| **Mod Manager (`Mods`)** | 6-layer discovery & bundle grouping, drag-and-drop `.vmod`/`.zip`/`.7z`/loose transactional installer (`pelite` PE64 classification, SHA-256 collision preview, 1-click rollback), **Toggleable Online Mod Update Checker (strict OFF = 0 sockets)** + **1-click Update Download → Staging**, **32+ curated & dynamic "How to Use" guides + searchable Hotkey Cheatsheet**, 19+ per-mod config editors (incl. `uw-options.ini` & `HUD169.ini`), and 156-file **VISE Integrity Doctor** |
| **Saves Manager (`Saves`)** | Binary save `manifest` slot inspector (`SARC0015` autosave, `SARC0000..` story slots, `Player`, `Profile`), atomic **`gta6hust.save_backup.v1` ZIP Vault** (512 MiB / 10,000-file zip-bomb guards, auto pre-restore/pre-import/pre-copy/pre-move snapshots), legacy `backups\saves-*` discovery, cross-console X ↔ S copy, and **non-admin NTFS Directory Junction / Linux POSIX symlink custom active saves folders** |
| **PortWatch VI (`PortWatch VI`)** | Live `portwatch-vi.xyz` ETag-cached tracker (strict allowlist, zero affiliate endpoints), exact `modeCounts` race ranking, local runner matching, 100-entry snapshot diff history with Left Rail unread badge, and **0%-idle-CPU `Condvar` background scheduler** (`Daily` default, `Manual`..`Weekly` or OFF) |
| **Diagnostics & Setup (`Diagnostics`)** | Virtualized NUL-sanitized ANSI Log Inspector, diagnostic ZIP bundle export, Backup Vault (auto/manual/snapshot/baseline/legacy) with unified diff & atomic restore, plus license-confirmed Setup/Repair Wizard |
| **Settings & Accessibility (`Settings`)** | **5 Built-In + Custom JSON Themes** (live DWM titlebar re-skinning), **Ultrawide Layout Mode** (`Compact Centered` vs `Full-Width UW`), foreground-only **XInput Controller Navigation**, zero-crate native **Discord Rich Presence** (Named Pipe / Unix Socket), GitHub PE64/SHA-256 **Launcher Self-Updater**, **Permission-Gated Local Drive Auto-Finder**, and full **WCAG Accessibility Suite** (5 Colorblind modes + ANSI daltonization, `85%–160%` UI Zoom, WCAG AAA High-Contrast, Semantic Badges, Strong Focus Rings, Reduced Motion, Relaxed Spacing, AccessKit UIA/AT-SPI) |

---

## Quick Start

### End Users (Prebuilt Releases — Windows x64)
Download from [GitHub Releases](https://github.com/Jhill1203/GTA6HUST-Launcher/releases):
- **Windows Per-User Setup Wizard (Zero-UAC)**: Run `GTA6HUST-Launcher-1.2.0-Setup.exe` (or `GTA6HUST-Launcher-1.2.0-x64.msi`).
- **Windows Portable**: Drop `GTA6HUST-Launcher.exe` into your GTA6HUST port root beside `PLAY.cmd` and run it.
- **Linux x86_64**: *Incomplete / work-in-progress — deferred to a future release (no prebuilt Linux binary ships in `v1.2.0`).*

### Building from Source (Windows x64)
Requires **Rust `1.95+`** (Rust 2024 edition; zero Node.js / zero WebView2):

```powershell
# Windows: test, build release binary (~10.94 MB), and build per-user Setup EXE + WiX v4 MSI
cargo test --bin GTA6HUST-Launcher
cargo build --release
powershell -NoProfile -ExecutionPolicy Bypass -File installer\build-installers.ps1 -Version 1.2.0
```

> **Linux Contributors (WIP):** Experimental Linux (`x86_64-unknown-linux-gnu`) scaffolding is included in the repo for future completion, but Linux builds/tests are currently incomplete and not supported for `v1.2.0`. See [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) for current Linux dependencies, `--root` / `--screenshot-view` / `--screenshot-state` QA flags, and contributor invariants.

---

## License

Licensed under the **MIT + NO CLAUDE License (`MITNC-1.0`)** (`SPDX-License-Identifier: LicenseRef-MITNC-1.0`). See [LICENSE](LICENSE) for the complete license text.

> **Source-Available License Notice:** `MITNC-1.0` grants MIT-style permissive rights to everyone **except** Anthropic, PBC, its affiliates, and its models/crawlers/services (including Claude, Claude Code, and ClaudeBot). Because of this party exclusion, `MITNC-1.0` is a source-available license rather than an OSI-approved open-source license.
>
> `GTA6HUST-Launcher` is an independent standalone utility program (separate from the GPL-3.0 Hustler port) and is not affiliated with or endorsed by Rockstar Games, Take-Two Interactive, Microsoft, or NVIDIA.
