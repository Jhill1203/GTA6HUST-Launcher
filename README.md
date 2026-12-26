# GTA6HUST Launcher

A **100% pure-native Rust GPU desktop launcher**, configuration studio, multi-runner manager, and 6-layer mod manager for the **GTA6HUST (Hustler)** PC port — built with [`eframe`](https://github.com/emilk/egui) / `egui` (`glow` OpenGL backend) with **zero WebView2, zero Chromium, and zero Electron**.

> **No game files or copyrighted assets are included in this repository.**
> This repository contains only open-source launcher code. When running locally beside your own legal copy configured in `game-dir.txt`, the launcher reads `xbs_splash.png` and `xbs_logo_480.png` read-only at runtime for its Vice-Noir Launch Hub banner and sidebar thumbnail (with a clean procedural fallback when absent).

---

## Highlights & Native Runtime Footprint

- **Single Native Process (Zero WebView2)**: Runs as one standalone Windows `.exe` with **0 child browser processes**.
- **Event-Driven Idle Efficiency**: Measured ~**0.30% avg single-core idle CPU** (`0.00%` on 6/10 idle intervals), **~119.5 MB flat private RAM** (`~95.5 MB` working set, `0.0 MB` drift), **~401 OS handles**, **20 threads**, and **~81 ms clean shutdown** with zero orphan processes.
- **Win32 Native Polish**: Windows 11 dark Vice-Noir caption tint (`DWMWA_USE_IMMERSIVE_DARK_MODE` + `DWMWA_CAPTION_COLOR`), `Segoe UI` / `Cascadia Mono` typography, native file/folder pickers (`rfd`), native OS drag-and-drop mod staging, and zero-global-hook input capture (no `WH_KEYBOARD_LL` / `WH_MOUSE_LL`).

---

## Feature Overview (6 Integrated Views)

1. **Launch Hub (`Home`)**
   - Direct `bin\larp.exe -skipToIIS` launch with full `PLAY.cmd` parity (sanitized baseline env, atomic first-run save copy `saves.new -> saves`, Series S `1920x1080` bootstrap, `play.log -> play-before.log` rotation, and exclusive `FILE_FLAG_DELETE_ON_CLOSE` cross-console `playing` lock).
   - Launch Modes: **Standard Launch**, **No Hustler Native Mods (`LARP_NO_MODS=1`)**, and **Full Vanilla Bypass** (temporary `bin\xinput1_4.dll` pause with crash-safe `.launcher\crash-recovery.json` auto-restore), plus zero-mutation Safe Mode KBM via `LARP_MNK_BINDINGS=.launcher\safe-bindings.ini`.
   - Series X (`data\`) vs Series S (`data-series-s\`) profile switcher, 6-chip Preflight Health Strip (with 1-click `vise.ini` `frame_gen_compat = safe` fix and stale `%TEMP%\hustler_*_ngxf*.marker` recovery), Quick Launch overrides (`rays.txt`, `dlss-preset.txt`, `rr-preset.txt`), and a collapsible virtualized ANSI Live Console Drawer.
2. **Runners Manager (`Runners`)**
   - Built-in Hustler profile plus strictly shallow read-only discovery of sibling/local runners (Hustler/CoinTosser, VODKA, LarpCity/CNF) and user-defined custom `.exe`/`.cmd`/`.ps1` runners.
   - Safe cross-runner isolation (`DataDirMode::RunnerLocal` and `EnvPolicy::MinimalPlusOverrides` by default for external runners, zero external lockfile writes, on-demand SHA-256 inspection, interactive `.cmd` detached-console guard).
3. **Graphics Studio (`Graphics`)**
   - Full schema coverage of all **133** `settings.ini` keys (`53` `[picture]` incl. 4 DualSense keys routed to Controls Lab + 3 hidden/preserved `idle()` keys, and `80` `[untested]` engine quality/RT/LOD keys) plus curated `LARP_*` advanced launch overrides.
   - Lossless 3-mode INI patcher (`FlatWithSectionHints` matching Hustler's file-wide `rposition` precedence so legacy keys like `shadow_soft_shadows` are never silently shadowed), dependency guardrails (DLSS/RR/Frame Gen/Reflex/Frame Warp), user preset snapshots, and per-view unsaved diff review.
4. **Controls & Bindings Lab (`Controls`)**
   - 3-way KBM arbitration banner (**TrueKeys** vs **Hustler Built-In `bindings.ini`** vs **VISE `vise-mnk.asi` Auto-Standby**) preventing dual-hook conflicts.
   - 2-tier `bin\truekeys.ini` editor: **Simple Mode** (65 atomic `ActionBindingDescriptor`s preserving paired `F13..F23` plumbing across `[native]`/`[common]`/`[foot]`/`[vehicle]`/`[aim]`) and **Expert Mode** (full 25-section AST preserving additive `[native]` duplicate keys, `# >>> generated` markers, comments, and CRLF).
   - Zero-global-hook **Key Capture Modal** (`single_key`, `chord`, `vk_only`, `pad_single`, `pad_combo` with on-demand Win32 `XInputGetState` polling) and 4-dialect key formatter (`truekeys`, `hustler`, `kerosene` spaced names, and decimal Win32 VKs for `ViceHook.ini` / `DrivingOverhaul.ini`).
   - Controller/DualSense panel (`ds_*` in `settings.ini` + `LARP_DS_*` env overrides + Lightbar color picker) and unified Mod Hotkeys & Conflict Matrix (`ViceHook.ini`, `DrivingOverhaul.ini`, `Kerosene\settings.ini`, `WardrobeStudio.ini`, `nofilter.luau`, `vise.ini`).
5. **Mod Manager & Installer (`Mods`)**
   - 6-layer ecosystem discovery & multi-layer bundle grouping (`bin\mods\`, VISE core `.vise-install-manifest.json`, `bin\plugins\`, `bin\scripts\` + preserved `scripts\.data\`, `bin\packages\`, `.vise-mods-manifest.json`, and external `<game>` manifests).
   - Transactional drag-and-drop / picker installer for `.vmod`, `.zip`, `.7z`, and loose files with pure-Rust `pelite` PE64 export/import auto-classification, SHA-256 collision resolution, bidirectional inactive-loader prompts (`vise-vfs`, `vise-textures`, `vise-luau`), non-destructive `.disabled/` vs `.launcher\disabled-staging\` quarantine, atomic rollback snapshots, hard read-only `<game-dir>` enforcement, per-mod config editor (17+ files), live NUL-sanitized `vise.log`/`play.log` health badges, and read-only VISE Core Integrity Doctor.
6. **Diagnostics, Backups & Setup (`Diagnostics`)**
   - Multi-source virtualized ANSI Log Inspector (`play.log`, `play-before.log`, NUL-sanitized `vise.log`, `crashes.log`, `render.pack.log`, `truekeys-status.txt`, per-mod logs) with live tailing and diagnostic bundle export.
   - Automatic & manual timestamped Backup Vault (`.launcher\backups\`, `.launcher\snapshots\`, `.launcher\baselines\`, plus read-only access to legacy `backups\truekeys.ini.before-w4.bak`) with unified diff preview and atomic rollback.
   - Port Setup, Repair & Cache panel (`game-dir.txt` validator, MS/NVIDIA license-confirmed `shadermaker`/`hustler` wizard, cache size breakdown, NGX crash marker cleaner).

---

## Building from Source (Windows x64)

### Requirements
- Rust `1.95+` (`x86_64-pc-windows-msvc` target)
- Visual Studio 2022 C++ Build Tools & Windows 10/11 SDK

### Build & Test
```powershell
# Run full unit test suite (uses isolated %TEMP% fixtures only)
cargo test --bin GTA6HUST-Launcher

# Build standalone release executable
cargo build --release
```

The standalone binary is built at `target\release\GTA6HUST-Launcher.exe`. Place it in the root of your GTA6HUST port folder beside `PLAY.cmd` (or pass `--root <path>` to target any installation folder).

### CLI Flags
- `--root <dir>` — Override the GTA6HUST port root directory (defaults to the executable's directory).
- `--screenshot-view=<home|runners|graphics|controls|mods|diagnostics>` — Capture a native GPU screenshot of a view and exit.
- `--screenshot-size=<WxH>` — Viewport dimensions for `--screenshot-view` (default `1280x800`).
- `--screenshot-state=<key_capture|mod_install>` — Optional deterministic modal state for visual QA.
- `--screenshot-out=<path.png>` — Output PNG file path.

---

## License

Licensed under the **GNU General Public License v3.0 or later** (`GPL-3.0-or-later`). See [LICENSE](LICENSE) for full terms.

This project is an independent open-source launcher utility and is not affiliated with or endorsed by Rockstar Games, Take-Two Interactive, Microsoft, or NVIDIA.
