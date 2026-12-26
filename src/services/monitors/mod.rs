use crate::core::locks::LockMonitor;
#[cfg(windows)]
use crate::core::locks::detect_running_game_processes_with_extra;
use crate::core::prefs;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult, EventEmitter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
#[cfg(windows)]
use std::collections::HashSet;
#[cfg(windows)]
use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::Ordering;
#[cfg(windows)]
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
#[cfg(windows)]
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW, EnumDisplayMonitors,
    EnumDisplaySettingsW, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MONITORINFOEXW, MonitorFromWindow,
};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed,
    SW_MAXIMIZE, SW_RESTORE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER,
    SetWindowPos, ShowWindow, WS_CHILD, WS_EX_TOOLWINDOW,
};
#[cfg(windows)]
use windows_core::{BOOL, PCWSTR};

#[cfg(windows)]
const MONITORINFOF_PRIMARY_FLAG: u32 = 1;
#[cfg(windows)]
const DISPLAY_DEVICE_ACTIVE_FLAG: u32 = 0x0000_0001;

/// Hustler (`hustler-pc/src/system/window.rs`) has no native `LARP_MONITOR`/`LARP_DISPLAY`
/// env var; `CreateWindowExA` initializes on `MONITOR_DEFAULTTOPRIMARY`, and Hustler's
/// `WM_WINDOWPOSCHANGED` handler natively snaps borderless bounds & updates monitor refresh Hz
/// whenever the window is moved externally via Win32 `SetWindowPos`.
pub const NATIVE_ENV_MONITOR_SUPPORTED: bool = false;
#[cfg(windows)]
pub const NATIVE_ENV_STRATEGY: &str = "win32_window_placement";
#[cfg(not(windows))]
pub const NATIVE_ENV_STRATEGY: &str = "linux_xrandr_wayland";
#[cfg(windows)]
pub const NATIVE_ENV_DETAIL: &str = "Hustler (crates/hustler-pc/src/system/window.rs) creates its initial window on MONITOR_DEFAULTTOPRIMARY with no LARP_MONITOR env var, and natively handles WM_WINDOWPOSCHANGED to snap borderless bounds and update refresh Hz when moved via Win32 SetWindowPos.";
#[cfg(not(windows))]
pub const NATIVE_ENV_DETAIL: &str = "On Linux, attached displays are enumerated via xrandr / wlr-randr / DRM. Window placement across displays is managed by your X11/Wayland compositor.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub index: usize,
    pub device_name: String,
    pub friendly_name: String,
    pub adapter_name: String,
    pub is_primary: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub work_x: i32,
    pub work_y: i32,
    pub work_width: i32,
    pub work_height: i32,
    pub refresh_hz: u32,
    pub bits_per_pel: u32,
    pub is_launcher_current: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RectI32 {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone)]
pub struct LiveWindowInfo {
    pub hwnd_raw: isize,
    pub pid: u32,
    pub rect: RectI32,
    pub style: u32,
    pub is_minimized: bool,
    pub monitor_device: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MoveWindowOutcome {
    pub moved: bool,
    pub hwnd: isize,
    pub from_device: Option<String>,
    pub to_device: String,
    pub target_rect: RectI32,
    pub borderless: bool,
}

pub fn handle(op: &str, params: Value, ctx: &AppContext) -> ApiResult<Value> {
    match op {
        "list" => Ok(build_monitor_state_payload(ctx)),
        "set_game_monitor" => handle_set_game_monitor(params, ctx),
        "swap_game_monitor" => handle_swap_game_monitor(params, ctx),
        "move_live_game" => handle_move_live_game(params, ctx),
        "move_launcher_window" => handle_move_launcher_window(params, ctx),
        other => Err(ApiError::not_found(format!(
            "Unknown monitors command: monitors:{other}"
        ))),
    }
}

fn handle_set_game_monitor(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let launcher_hwnd = ctx.hwnd_raw.load(Ordering::Relaxed);
    let monitors = enumerate_monitors(launcher_hwnd);

    let raw_dev = params
        .get("device_name")
        .and_then(|v| v.as_str())
        .map(str::trim);

    let normalized_target: Option<String> = match raw_dev {
        None | Some("") => None,
        Some(s) if s.eq_ignore_ascii_case("primary") || s.eq_ignore_ascii_case("auto") => None,
        Some(dev) => {
            let matched = monitors
                .iter()
                .find(|m| m.device_name.eq_ignore_ascii_case(dev))
                .ok_or_else(|| {
                    ApiError::validation(format!(
                        "Display `{dev}` is not currently attached. Refresh displays and try again."
                    ))
                })?;
            Some(matched.device_name.clone())
        }
    };

    let mut current_prefs = prefs::load_prefs(&ctx.paths);
    current_prefs.target_game_monitor = normalized_target;
    prefs::save_prefs(ctx, &current_prefs)?;

    let payload = build_monitor_state_payload(ctx);
    ctx.emitter.emit("monitors_changed", payload.clone());
    Ok(payload)
}

fn handle_swap_game_monitor(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let also_move_live = params
        .get("also_move_live")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let launcher_hwnd = ctx.hwnd_raw.load(Ordering::Relaxed);
    let monitors = enumerate_monitors(launcher_hwnd);
    if monitors.is_empty() {
        return Err(ApiError::io("No attached Windows displays were detected."));
    }

    let mut current_prefs = prefs::load_prefs(&ctx.paths);
    let next = cycle_next_monitor(&monitors, current_prefs.target_game_monitor.as_deref())
        .cloned()
        .ok_or_else(|| ApiError::io("Failed to select next monitor."))?;

    current_prefs.target_game_monitor = if next.is_primary {
        None
    } else {
        Some(next.device_name.clone())
    };
    prefs::save_prefs(ctx, &current_prefs)?;

    let mut live_move: Option<MoveWindowOutcome> = None;
    if also_move_live {
        if let Some(win) = find_live_game_window(ctx) {
            if let Ok(outcome) = move_hwnd_to_monitor(win.hwnd_raw, &next, true, false) {
                live_move = Some(outcome);
            }
        }
    }

    let state = build_monitor_state_payload(ctx);
    ctx.emitter.emit("monitors_changed", state.clone());

    let mut result = state;
    if let Some(obj) = result.as_object_mut() {
        obj.insert("swapped_to".to_string(), json!(next.device_name));
        obj.insert("swapped_to_index".to_string(), json!(next.index));
        obj.insert("moved_live_game".to_string(), json!(live_move.is_some()));
        if let Some(outcome) = live_move {
            obj.insert("live_move".to_string(), json!(outcome));
        }
    }
    Ok(result)
}

fn handle_move_live_game(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let launcher_hwnd = ctx.hwnd_raw.load(Ordering::Relaxed);
    let monitors = enumerate_monitors(launcher_hwnd);
    if monitors.is_empty() {
        return Err(ApiError::io("No attached Windows displays were detected."));
    }

    let game_win = find_live_game_window(ctx).ok_or_else(|| {
        ApiError::not_found(
            "No visible running game window found. Launch Grand Theft Auto VI first.",
        )
    })?;

    let swap_next = params
        .get("swap_next")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let raw_dev = params
        .get("device_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let target = if let Some(dev) = raw_dev {
        if dev.eq_ignore_ascii_case("primary") || dev.eq_ignore_ascii_case("auto") {
            resolve_effective_target(&monitors, None)
        } else {
            monitors
                .iter()
                .find(|m| m.device_name.eq_ignore_ascii_case(dev))
        }
        .ok_or_else(|| ApiError::validation(format!("Display `{dev}` is not currently attached.")))?
    } else if swap_next {
        cycle_next_monitor(&monitors, game_win.monitor_device.as_deref())
            .ok_or_else(|| ApiError::io("Failed to determine next monitor."))?
    } else {
        let current_prefs = prefs::load_prefs(&ctx.paths);
        resolve_effective_target(&monitors, current_prefs.target_game_monitor.as_deref())
            .ok_or_else(|| ApiError::io("Failed to resolve target monitor."))?
    };

    let outcome = move_hwnd_to_monitor(game_win.hwnd_raw, target, true, false)?;

    let updated = build_monitor_state_payload(ctx);
    ctx.emitter.emit("monitors_changed", updated);

    Ok(json!({
        "moved": outcome.moved,
        "hwnd": outcome.hwnd,
        "from_device": outcome.from_device,
        "to_device": outcome.to_device,
        "target_rect": outcome.target_rect,
        "borderless": outcome.borderless,
    }))
}

fn handle_move_launcher_window(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let hwnd_raw = ctx.hwnd_raw.load(Ordering::Relaxed);
    if hwnd_raw == 0 {
        return Err(ApiError::validation(
            "Launcher window handle is not initialized yet.",
        ));
    }

    let monitors = enumerate_monitors(hwnd_raw);
    if monitors.is_empty() {
        return Err(ApiError::io("No attached Windows displays were detected."));
    }

    let current_device = monitor_device_for_hwnd(hwnd_raw);
    let swap_next = params
        .get("swap_next")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let raw_dev = params
        .get("device_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let target = if let Some(dev) = raw_dev {
        if dev.eq_ignore_ascii_case("primary") || dev.eq_ignore_ascii_case("auto") {
            resolve_effective_target(&monitors, None)
        } else {
            monitors
                .iter()
                .find(|m| m.device_name.eq_ignore_ascii_case(dev))
        }
        .ok_or_else(|| ApiError::validation(format!("Display `{dev}` is not currently attached.")))?
    } else if swap_next {
        cycle_next_monitor(&monitors, current_device.as_deref())
            .ok_or_else(|| ApiError::io("Failed to determine next monitor."))?
    } else {
        resolve_effective_target(&monitors, None)
            .ok_or_else(|| ApiError::io("Failed to resolve primary monitor."))?
    };

    let outcome = move_hwnd_to_monitor(hwnd_raw, target, false, false)?;

    let updated = build_monitor_state_payload(ctx);
    ctx.emitter.emit("monitors_changed", updated);

    Ok(json!({
        "moved": outcome.moved,
        "hwnd": outcome.hwnd,
        "from_device": outcome.from_device,
        "to_device": outcome.to_device,
        "target_rect": outcome.target_rect,
    }))
}

/// Builds the canonical `monitors:list` / `monitors_changed` JSON payload.
pub fn build_monitor_state_payload(ctx: &AppContext) -> Value {
    let launcher_hwnd = ctx.hwnd_raw.load(Ordering::Relaxed);
    let monitors = enumerate_monitors(launcher_hwnd);
    let current_prefs = prefs::load_prefs(&ctx.paths);
    let effective = resolve_effective_target(&monitors, current_prefs.target_game_monitor.as_deref());
    let launcher_device = monitors
        .iter()
        .find(|m| m.is_launcher_current)
        .map(|m| m.device_name.clone())
        .or_else(|| monitor_device_for_hwnd(launcher_hwnd));

    let live_win = find_live_game_window(ctx);
    let live_game_monitor = live_win.as_ref().and_then(|w| w.monitor_device.clone());
    let live_game_hwnd = live_win.as_ref().map(|w| w.hwnd_raw);
    let live_game_running = live_win.is_some() || ctx.locks.is_game_running();

    json!({
        "monitors": monitors,
        "count": monitors.len(),
        "multi_monitor": monitors.len() > 1,
        "target_game_monitor": current_prefs.target_game_monitor,
        "effective_target_device": effective.map(|m| m.device_name.clone()),
        "launcher_monitor_device": launcher_device,
        "live_game_running": live_game_running,
        "live_game_monitor": live_game_monitor,
        "live_game_hwnd": live_game_hwnd,
        "native_env_support": {
            "supported": NATIVE_ENV_MONITOR_SUPPORTED,
            "env_var": Value::Null,
            "strategy": NATIVE_ENV_STRATEGY,
            "detail": NATIVE_ENV_DETAIL,
        }
    })
}

/// Pure resolver: returns the configured target monitor if currently connected,
/// otherwise falls back to the Primary display (or index 0).
pub fn resolve_effective_target<'a>(
    monitors: &'a [MonitorInfo],
    target_device: Option<&str>,
) -> Option<&'a MonitorInfo> {
    if let Some(dev) = target_device.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(found) = monitors
            .iter()
            .find(|m| m.device_name.eq_ignore_ascii_case(dev))
        {
            return Some(found);
        }
    }
    monitors
        .iter()
        .find(|m| m.is_primary)
        .or_else(|| monitors.first())
}

/// Pure monitor cycle helper: advances `(current_idx + 1) % monitors.len()`.
pub fn cycle_next_monitor<'a>(
    monitors: &'a [MonitorInfo],
    current_device: Option<&str>,
) -> Option<&'a MonitorInfo> {
    if monitors.is_empty() {
        return None;
    }
    let current_idx = resolve_effective_target(monitors, current_device)
        .and_then(|cur| {
            monitors
                .iter()
                .position(|m| m.device_name.eq_ignore_ascii_case(&cur.device_name))
        })
        .unwrap_or(0);
    let next_idx = (current_idx + 1) % monitors.len();
    monitors.get(next_idx)
}

/// Determines whether a top-level game window is borderless/popup (`WS_POPUP` without `WS_CAPTION`).
pub fn is_borderless_window_style(style: u32) -> bool {
    const WS_CAPTION_MASK: u32 = 0x00C0_0000;
    (style & WS_CAPTION_MASK) == 0
}

/// Pure target rect calculator for game windows:
/// - Borderless/popup windows fill the target monitor's full `rcMonitor` bounds.
/// - Titled windowed mode preserves aspect ratio, clamps to `rcWork` if the target monitor is
///   smaller, and centers cleanly within `rcWork` (supporting negative multi-monitor coordinates).
pub fn compute_game_target_rect(
    current_rect: RectI32,
    is_borderless: bool,
    target: &MonitorInfo,
) -> RectI32 {
    if is_borderless {
        return RectI32 {
            x: target.x,
            y: target.y,
            width: target.width.max(1),
            height: target.height.max(1),
        };
    }

    let work_w = target.work_width.max(1);
    let work_h = target.work_height.max(1);
    let cur_w = current_rect.width.max(320);
    let cur_h = current_rect.height.max(200);

    let (w, h) = fit_aspect_within(cur_w, cur_h, work_w, work_h);
    let x = target.work_x + (work_w - w) / 2;
    let y = target.work_y + (work_h - h) / 2;

    RectI32 {
        x,
        y,
        width: w,
        height: h,
    }
}

/// Pure target rect calculator for the Launcher's own window:
/// Centers cleanly within target's `rcWork`, preserving size when it fits and clamping cleanly
/// if the target display's work area is smaller.
pub fn compute_launcher_target_rect(current_rect: RectI32, target: &MonitorInfo) -> RectI32 {
    let work_w = target.work_width.max(320);
    let work_h = target.work_height.max(240);
    let cur_w = current_rect.width.max(320);
    let cur_h = current_rect.height.max(240);

    let w = if cur_w <= work_w {
        cur_w
    } else {
        (work_w - 24).max(320).min(work_w)
    };
    let h = if cur_h <= work_h {
        cur_h
    } else {
        (work_h - 24).max(240).min(work_h)
    };

    let x = target.work_x + (work_w - w) / 2;
    let y = target.work_y + (work_h - h) / 2;

    RectI32 {
        x,
        y,
        width: w,
        height: h,
    }
}

/// Scales `(w, h)` down to fit inside `(max_w, max_h)` preserving aspect ratio (no upscaling).
fn fit_aspect_within(w: i32, h: i32, max_w: i32, max_h: i32) -> (i32, i32) {
    let w64 = i64::from(w.max(1));
    let h64 = i64::from(h.max(1));
    let mw64 = i64::from(max_w.max(1));
    let mh64 = i64::from(max_h.max(1));
    if w64 <= mw64 && h64 <= mh64 {
        return (w64 as i32, h64 as i32);
    }
    if w64 * mh64 > h64 * mw64 {
        (mw64 as i32, ((h64 * mw64) / w64).max(1) as i32)
    } else {
        (((w64 * mh64) / h64).max(1) as i32, mh64 as i32)
    }
}

/// Spawns a bounded background thread after launching the game that snaps its visible top-level
/// window onto `target_device` once created (Windows only; no-op on Linux Wayland/X11).
#[cfg(windows)]
pub fn spawn_launch_monitor_watcher(
    launched_pid: u32,
    watched_process_name: String,
    target_device: String,
    locks: Arc<LockMonitor>,
    emitter: EventEmitter,
) {
    if target_device.trim().is_empty() {
        return;
    }

    std::thread::Builder::new()
        .name("game-monitor-snap".to_string())
        .spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(30);

            while Instant::now() < deadline {
                // Exit early if game exited before creating a window.
                let snap = locks.snapshot();
                let still_running = snap.pid == Some(launched_pid)
                    || snap
                        .active_processes
                        .iter()
                        .any(|p| p.pid == launched_pid || p.name.eq_ignore_ascii_case(&watched_process_name));
                if !still_running && !snap.is_locked() {
                    break;
                }

                let monitors = enumerate_monitors(0);
                let Some(target) = monitors
                    .iter()
                    .find(|m| m.device_name.eq_ignore_ascii_case(&target_device))
                    .cloned()
                else {
                    break;
                };

                if let Some(win) = find_live_game_window_for_pids(
                    &collect_candidate_pids(Some(launched_pid), Some(&watched_process_name), &snap),
                ) {
                    let already_on_target = win
                        .monitor_device
                        .as_deref()
                        .is_some_and(|d| d.eq_ignore_ascii_case(&target.device_name));

                    if already_on_target {
                        break;
                    }

                    let _ = move_hwnd_to_monitor(win.hwnd_raw, &target, true, true);
                    // Give Hustler's WM_WINDOWPOSCHANGED / WM_DPICHANGED a brief settle tick.
                    std::thread::sleep(Duration::from_millis(350));
                    // Verify placement; if DPI change shifted it back, apply one final snap.
                    let current_dev = monitor_device_for_hwnd(win.hwnd_raw);
                    if !current_dev
                        .as_deref()
                        .is_some_and(|d| d.eq_ignore_ascii_case(&target.device_name))
                    {
                        let _ = move_hwnd_to_monitor(win.hwnd_raw, &target, true, true);
                    }
                    emitter.emit(
                        "monitors_changed",
                        json!({
                            "snapped_on_launch": true,
                            "to_device": target.device_name,
                            "hwnd": win.hwnd_raw,
                        }),
                    );
                    break;
                }

                std::thread::sleep(Duration::from_millis(250));
            }
        })
        .ok();
}

/// Enumerates all attached Windows monitors using Win32 `EnumDisplayMonitors`,
/// `GetMonitorInfoW`, `EnumDisplayDevicesW`, and `EnumDisplaySettingsW`.
#[cfg(windows)]
pub fn enumerate_monitors(launcher_hwnd: isize) -> Vec<MonitorInfo> {
    let launcher_device = monitor_device_for_hwnd(launcher_hwnd);
    let mut raw_list: Vec<RawMonitorEntry> = Vec::new();

    unsafe extern "system" fn enum_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _clip: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let list = unsafe { &mut *(lparam.0 as *mut Vec<RawMonitorEntry>) };
        let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        let ok = unsafe {
            GetMonitorInfoW(hmon, (&raw mut info.monitorInfo) as *mut MONITORINFO).as_bool()
        };
        if ok {
            let device_name = utf16_cstr_to_string(&info.szDevice);
            let rc_mon = info.monitorInfo.rcMonitor;
            let rc_work = info.monitorInfo.rcWork;
            let is_primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY_FLAG) != 0;

            let (friendly_name, adapter_name) = query_display_names(&info.szDevice, &device_name);
            let (refresh_hz, bits_per_pel, dm_w, dm_h) = query_display_mode(&info.szDevice);

            let width = (rc_mon.right - rc_mon.left).max(0);
            let height = (rc_mon.bottom - rc_mon.top).max(0);

            list.push(RawMonitorEntry {
                device_name,
                friendly_name,
                adapter_name,
                is_primary,
                x: rc_mon.left,
                y: rc_mon.top,
                width: if width > 0 { width } else { dm_w as i32 },
                height: if height > 0 { height } else { dm_h as i32 },
                work_x: rc_work.left,
                work_y: rc_work.top,
                work_width: (rc_work.right - rc_work.left).max(0),
                work_height: (rc_work.bottom - rc_work.top).max(0),
                refresh_hz,
                bits_per_pel,
            });
        }
        BOOL(1)
    }

    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_cb),
            LPARAM(&raw mut raw_list as isize),
        );
    }

    // Deterministic order: Primary monitor first (#1), then left-to-right, top-to-bottom.
    raw_list.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.x.cmp(&b.x))
            .then_with(|| a.y.cmp(&b.y))
            .then_with(|| a.device_name.cmp(&b.device_name))
    });

    raw_list
        .into_iter()
        .enumerate()
        .map(|(idx, m)| {
            let is_launcher_current = launcher_device
                .as_deref()
                .is_some_and(|d| d.eq_ignore_ascii_case(&m.device_name));
            MonitorInfo {
                index: idx,
                device_name: m.device_name,
                friendly_name: m.friendly_name,
                adapter_name: m.adapter_name,
                is_primary: m.is_primary,
                x: m.x,
                y: m.y,
                width: m.width,
                height: m.height,
                work_x: m.work_x,
                work_y: m.work_y,
                work_width: m.work_width,
                work_height: m.work_height,
                refresh_hz: m.refresh_hz,
                bits_per_pel: m.bits_per_pel,
                is_launcher_current,
            }
        })
        .collect()
}

#[cfg(windows)]
struct RawMonitorEntry {
    device_name: String,
    friendly_name: String,
    adapter_name: String,
    is_primary: bool,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    work_x: i32,
    work_y: i32,
    work_width: i32,
    work_height: i32,
    refresh_hz: u32,
    bits_per_pel: u32,
}

#[cfg(windows)]
fn query_display_names(device_w: &[u16], device_name: &str) -> (String, String) {
    let mut adapter_name = String::new();
    let mut friendly_name = String::new();

    unsafe {
        // 1. Find GPU adapter string matching this display device name.
        for dev_num in 0..32u32 {
            let mut dd: DISPLAY_DEVICEW = std::mem::zeroed();
            dd.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
            if !EnumDisplayDevicesW(PCWSTR::null(), dev_num, &mut dd, 0).as_bool() {
                break;
            }
            let cur_name = utf16_cstr_to_string(&dd.DeviceName);
            if cur_name.eq_ignore_ascii_case(device_name) {
                adapter_name = utf16_cstr_to_string(&dd.DeviceString);
                break;
            }
        }

        // 2. Query attached monitor friendly name (preferring DISPLAY_DEVICE_ACTIVE).
        let mut fallback_friendly = String::new();
        for mon_num in 0..8u32 {
            let mut mon_dd: DISPLAY_DEVICEW = std::mem::zeroed();
            mon_dd.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
            if !EnumDisplayDevicesW(PCWSTR(device_w.as_ptr()), mon_num, &mut mon_dd, 0).as_bool() {
                break;
            }
            let s = utf16_cstr_to_string(&mon_dd.DeviceString);
            if s.is_empty() {
                continue;
            }
            if (mon_dd.StateFlags.0 & DISPLAY_DEVICE_ACTIVE_FLAG) != 0 {
                friendly_name = s;
                break;
            }
            if fallback_friendly.is_empty() {
                fallback_friendly = s;
            }
        }
        if friendly_name.is_empty() {
            friendly_name = fallback_friendly;
        }
    }

    if friendly_name.is_empty() {
        friendly_name = if !adapter_name.is_empty() {
            adapter_name.clone()
        } else {
            device_name
                .trim_start_matches(r"\\.\")
                .to_string()
        };
    }

    (friendly_name, adapter_name)
}

#[cfg(windows)]
fn query_display_mode(device_w: &[u16]) -> (u32, u32, u32, u32) {
    unsafe {
        let mut mode: DEVMODEW = std::mem::zeroed();
        mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        if EnumDisplaySettingsW(PCWSTR(device_w.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode)
            .as_bool()
        {
            (
                mode.dmDisplayFrequency,
                mode.dmBitsPerPel,
                mode.dmPelsWidth,
                mode.dmPelsHeight,
            )
        } else {
            (0, 0, 0, 0)
        }
    }
}

#[cfg(windows)]
pub fn monitor_device_for_hwnd(hwnd_raw: isize) -> Option<String> {
    if hwnd_raw == 0 {
        return None;
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return None;
        }
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if hmon.0.is_null() {
            return None;
        }
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, (&raw mut info.monitorInfo) as *mut MONITORINFO).as_bool() {
            let name = utf16_cstr_to_string(&info.szDevice);
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

#[cfg(windows)]
fn collect_candidate_pids(
    explicit_pid: Option<u32>,
    extra_exe: Option<&str>,
    snap: &crate::core::locks::GameStateSnapshot,
) -> HashSet<u32> {
    let mut pids = HashSet::new();
    if let Some(p) = explicit_pid {
        pids.insert(p);
    }
    if let Some(p) = snap.pid {
        pids.insert(p);
    }
    for proc in &snap.active_processes {
        if !proc.name.eq_ignore_ascii_case("shadermaker.exe") {
            pids.insert(proc.pid);
        }
    }
    for proc in detect_running_game_processes_with_extra(extra_exe) {
        if !proc.name.eq_ignore_ascii_case("shadermaker.exe") {
            pids.insert(proc.pid);
        }
    }
    pids
}

/// Locates the primary visible top-level window belonging to the running game (`larp.exe`,
/// `vodka.exe`, `hustler.exe`, `victory.exe`, or active runner PID), skipping console windows
/// and tiny helper windows (such as Hustler's 10x10 `on_top` helper).
#[cfg(windows)]
pub fn find_live_game_window(ctx: &AppContext) -> Option<LiveWindowInfo> {
    let snap = ctx.locks.snapshot();
    let pids = collect_candidate_pids(None, None, &snap);
    find_live_game_window_for_pids(&pids)
}

#[cfg(windows)]
fn find_live_game_window_for_pids(pids: &HashSet<u32>) -> Option<LiveWindowInfo> {
    if pids.is_empty() {
        return None;
    }

    struct SearchCtx<'a> {
        pids: &'a HashSet<u32>,
        candidates: Vec<LiveWindowInfo>,
    }

    unsafe extern "system" fn enum_win_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let sctx = unsafe { &mut *(lparam.0 as *mut SearchCtx<'_>) };
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if !sctx.pids.contains(&pid) {
            return BOOL(1);
        }

        let visible = unsafe { IsWindowVisible(hwnd).as_bool() };
        if !visible {
            return BOOL(1);
        }

        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) as u32 };
        let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 };
        if (style & WS_CHILD.0) != 0 || (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }

        // Skip Windows Console host windows (e.g. from interactive .cmd runners).
        let mut class_buf = [0u16; 128];
        let class_len = unsafe { GetClassNameW(hwnd, &mut class_buf) } as usize;
        if class_len > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..class_len]);
            if class_name.eq_ignore_ascii_case("ConsoleWindowClass")
                || class_name.eq_ignore_ascii_case("PseudoConsoleWindow")
            {
                return BOOL(1);
            }
        }

        let is_minimized = unsafe { IsIconic(hwnd).as_bool() };
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
            return BOOL(1);
        }
        let width = (rect.right - rect.left).max(0);
        let height = (rect.bottom - rect.top).max(0);

        // Skip tiny helper / dummy windows (like Hustler's 10x10 on_top window) unless minimized.
        if !is_minimized && (width < 200 || height < 150) {
            return BOOL(1);
        }

        let hwnd_raw = hwnd.0 as isize;
        let monitor_device = monitor_device_for_hwnd(hwnd_raw);
        sctx.candidates.push(LiveWindowInfo {
            hwnd_raw,
            pid,
            rect: RectI32 {
                x: rect.left,
                y: rect.top,
                width,
                height,
            },
            style,
            is_minimized,
            monitor_device,
        });

        BOOL(1)
    }

    let mut search = SearchCtx {
        pids,
        candidates: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_win_cb), LPARAM(&raw mut search as isize));
    }

    // Prefer non-minimized window with largest client/window area (main game viewport).
    search.candidates.sort_by(|a, b| {
        a.is_minimized.cmp(&b.is_minimized).then_with(|| {
            let area_a = i64::from(a.rect.width) * i64::from(a.rect.height);
            let area_b = i64::from(b.rect.width) * i64::from(b.rect.height);
            area_b.cmp(&area_a)
        })
    });

    search.candidates.into_iter().next()
}

#[cfg(windows)]
fn move_hwnd_to_monitor(
    hwnd_raw: isize,
    target: &MonitorInfo,
    is_game_window: bool,
    no_activate: bool,
) -> ApiResult<MoveWindowOutcome> {
    if hwnd_raw == 0 {
        return Err(ApiError::validation("Window handle is null."));
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return Err(ApiError::not_found("Target window is no longer open."));
        }
    }

    let from_device = monitor_device_for_hwnd(hwnd_raw);

    let (was_zoomed, style, current_rect) = unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let zoomed = IsZoomed(hwnd).as_bool();
        if zoomed && !is_game_window {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r)
            .map_err(|e| ApiError::io(format!("GetWindowRect failed: {e}")))?;
        (
            zoomed,
            style,
            RectI32 {
                x: r.left,
                y: r.top,
                width: (r.right - r.left).max(1),
                height: (r.bottom - r.top).max(1),
            },
        )
    };

    let borderless = is_game_window && is_borderless_window_style(style);
    let target_rect = if is_game_window {
        compute_game_target_rect(current_rect, borderless, target)
    } else {
        compute_launcher_target_rect(current_rect, target)
    };

    let mut flags = SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED;
    if no_activate {
        flags |= SWP_NOACTIVATE;
    }

    unsafe {
        SetWindowPos(
            hwnd,
            None,
            target_rect.x,
            target_rect.y,
            target_rect.width,
            target_rect.height,
            flags,
        )
        .map_err(|e| ApiError::io(format!("SetWindowPos failed: {e}")))?;

        // Handle Per-Monitor-V2 DPI transitions across mismatched scale displays:
        // if WM_DPICHANGED altered the proposed rect, apply one follow-up pass.
        let settled_dev = monitor_device_for_hwnd(hwnd_raw);
        let mut after_r = RECT::default();
        let rect_ok = GetWindowRect(hwnd, &mut after_r).is_ok();
        let needs_reapply = !settled_dev
            .as_deref()
            .is_some_and(|d| d.eq_ignore_ascii_case(&target.device_name))
            || (borderless
                && rect_ok
                && ((after_r.right - after_r.left) != target_rect.width
                    || (after_r.bottom - after_r.top) != target_rect.height));

        if needs_reapply {
            let _ = SetWindowPos(
                hwnd,
                None,
                target_rect.x,
                target_rect.y,
                target_rect.width,
                target_rect.height,
                flags,
            );
        }

        if was_zoomed && !is_game_window {
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        }
    }

    Ok(MoveWindowOutcome {
        moved: true,
        hwnd: hwnd_raw,
        from_device,
        to_device: target.device_name.clone(),
        target_rect,
        borderless,
    })
}

#[cfg(windows)]
fn utf16_cstr_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().to_string()
}

/// Parses `xrandr --query` stdout into normalized `MonitorInfo` entries (works on X11 and XWayland).
pub fn parse_xrandr_output(stdout: &str) -> Vec<MonitorInfo> {
    let mut parsed: Vec<MonitorInfo> = Vec::new();
    let mut current: Option<MonitorInfo> = None;

    for line in stdout.lines() {
        if !line.starts_with(' ') && !line.starts_with('\t') {
            if let Some(m) = current.take() {
                parsed.push(m);
            }
            let mut parts = line.split_whitespace();
            let Some(output_name) = parts.next() else {
                continue;
            };
            let Some(status) = parts.next() else {
                continue;
            };
            if status != "connected" {
                continue;
            }
            let rest: Vec<&str> = parts.collect();
            let is_primary = rest.iter().any(|&tok| tok == "primary");
            let geom = rest.iter().find_map(|tok| parse_xrandr_geometry(tok));
            let Some((width, height, x, y)) = geom else {
                continue;
            };
            current = Some(MonitorInfo {
                index: 0,
                device_name: output_name.to_string(),
                friendly_name: format!("Display {output_name}"),
                adapter_name: "Linux XRandR/Wayland".to_string(),
                is_primary,
                x,
                y,
                width,
                height,
                work_x: x,
                work_y: y,
                work_width: width,
                work_height: height,
                refresh_hz: 60,
                bits_per_pel: 24,
                is_launcher_current: false,
            });
        } else if let Some(ref mut mon) = current {
            // Mode line: `   2560x1440    143.99*+ 120.00   60.00`
            for tok in line.split_whitespace().skip(1) {
                if tok.contains('*') {
                    let clean: String = tok
                        .chars()
                        .take_while(|c| c.is_ascii_digit() || *c == '.')
                        .collect();
                    if let Ok(hz_f) = clean.parse::<f64>() {
                        let hz = hz_f.round().clamp(1.0, 1000.0) as u32;
                        mon.refresh_hz = hz;
                    }
                    break;
                }
            }
        }
    }
    if let Some(m) = current.take() {
        parsed.push(m);
    }

    // Ensure at least one monitor is flagged primary if xrandr omitted `primary`
    if !parsed.is_empty() && !parsed.iter().any(|m| m.is_primary) {
        parsed[0].is_primary = true;
    }

    parsed.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.x.cmp(&b.x))
            .then_with(|| a.y.cmp(&b.y))
            .then_with(|| a.device_name.cmp(&b.device_name))
    });
    for (idx, m) in parsed.iter_mut().enumerate() {
        m.index = idx;
    }
    parsed
}

fn parse_xrandr_geometry(tok: &str) -> Option<(i32, i32, i32, i32)> {
    // Format: `2560x1440+0+0` or `1920x1080-1920+180`
    let (size_part, pos_part) = {
        let sign_idx = tok.find(['+', '-'])?;
        (&tok[..sign_idx], &tok[sign_idx..])
    };
    let (w_str, h_str) = size_part.split_once('x')?;
    let width = w_str.parse::<i32>().ok()?;
    let height = h_str.parse::<i32>().ok()?;
    if width <= 0 || height <= 0 {
        return None;
    }
    // Find second sign in `pos_part` (after index 0)
    let second_sign = pos_part[1..].find(['+', '-']).map(|i| i + 1)?;
    let x = pos_part[..second_sign].parse::<i32>().ok()?;
    let y = pos_part[second_sign..].parse::<i32>().ok()?;
    Some((width, height, x, y))
}

#[cfg(not(windows))]
pub fn enumerate_monitors(_launcher_hwnd: isize) -> Vec<MonitorInfo> {
    if let Ok(out) = std::process::Command::new("xrandr").arg("--query").output() {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            let list = parse_xrandr_output(&text);
            if !list.is_empty() {
                return list;
            }
        }
    }
    if let Ok(out) = std::process::Command::new("wlr-randr").output() {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            let list = parse_wlr_randr_output(&text);
            if !list.is_empty() {
                return list;
            }
        }
    }
    enumerate_drm_fallback()
}

#[cfg(not(windows))]
fn parse_wlr_randr_output(stdout: &str) -> Vec<MonitorInfo> {
    let mut out = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut cur_w = 0i32;
    let mut cur_h = 0i32;
    let mut cur_x = 0i32;
    let mut cur_y = 0i32;
    let mut cur_hz = 60u32;

    let flush = |out: &mut Vec<MonitorInfo>,
                 name: &mut Option<String>,
                 w: &mut i32,
                 h: &mut i32,
                 x: &mut i32,
                 y: &mut i32,
                 hz: &mut u32| {
        if let Some(dev) = name.take() {
            if *w > 0 && *h > 0 {
                let idx = out.len();
                out.push(MonitorInfo {
                    index: idx,
                    device_name: dev.clone(),
                    friendly_name: format!("Display {dev}"),
                    adapter_name: "Linux Wayland".to_string(),
                    is_primary: idx == 0,
                    x: *x,
                    y: *y,
                    width: *w,
                    height: *h,
                    work_x: *x,
                    work_y: *y,
                    work_width: *w,
                    work_height: *h,
                    refresh_hz: *hz,
                    bits_per_pel: 24,
                    is_launcher_current: false,
                });
            }
        }
        *w = 0;
        *h = 0;
        *x = 0;
        *y = 0;
        *hz = 60;
    };

    for line in stdout.lines() {
        if !line.starts_with(' ') && !line.starts_with('\t') {
            flush(&mut out, &mut cur_name, &mut cur_w, &mut cur_h, &mut cur_x, &mut cur_y, &mut cur_hz);
            if let Some(tok) = line.split_whitespace().next() {
                if !tok.is_empty() {
                    cur_name = Some(tok.to_string());
                }
            }
        } else {
            let trimmed = line.trim();
            if trimmed.contains("current") {
                // `2560x1440 px, 144.000000 Hz (preferred, current)`
                if let Some(res_tok) = trimmed.split_whitespace().next() {
                    if let Some((ws, hs)) = res_tok.split_once('x') {
                        if let (Ok(w), Ok(h)) = (ws.parse::<i32>(), hs.parse::<i32>()) {
                            cur_w = w;
                            cur_h = h;
                        }
                    }
                }
                if let Some((_, after_comma)) = trimmed.split_once(',') {
                    if let Some(hz_tok) = after_comma.split_whitespace().next() {
                        if let Ok(hz_f) = hz_tok.parse::<f64>() {
                            cur_hz = hz_f.round().clamp(1.0, 1000.0) as u32;
                        }
                    }
                }
            } else if let Some(pos) = trimmed.strip_prefix("Position:") {
                if let Some((xs, ys)) = pos.trim().split_once(',') {
                    if let (Ok(x), Ok(y)) = (xs.trim().parse::<i32>(), ys.trim().parse::<i32>()) {
                        cur_x = x;
                        cur_y = y;
                    }
                }
            }
        }
    }
    flush(&mut out, &mut cur_name, &mut cur_w, &mut cur_h, &mut cur_x, &mut cur_y, &mut cur_hz);
    out
}

#[cfg(not(windows))]
fn enumerate_drm_fallback() -> Vec<MonitorInfo> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else {
        return out;
    };
    let mut x_cursor = 0i32;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.contains('-') {
            continue;
        }
        let status = std::fs::read_to_string(entry.path().join("status")).unwrap_or_default();
        if status.trim() != "connected" {
            continue;
        }
        let modes = std::fs::read_to_string(entry.path().join("modes")).unwrap_or_default();
        let Some(first_mode) = modes.lines().next() else {
            continue;
        };
        let Some((ws, hs)) = first_mode.trim().split_once('x') else {
            continue;
        };
        let (Ok(w), Ok(h)) = (ws.parse::<i32>(), hs.parse::<i32>()) else {
            continue;
        };
        let idx = out.len();
        let short_name = name.split_once('-').map(|(_, rest)| rest).unwrap_or(&name);
        out.push(MonitorInfo {
            index: idx,
            device_name: short_name.to_string(),
            friendly_name: format!("Display {short_name}"),
            adapter_name: "Linux DRM".to_string(),
            is_primary: idx == 0,
            x: x_cursor,
            y: 0,
            width: w,
            height: h,
            work_x: x_cursor,
            work_y: 0,
            work_width: w,
            work_height: h,
            refresh_hz: 60,
            bits_per_pel: 24,
            is_launcher_current: false,
        });
        x_cursor = x_cursor.saturating_add(w);
    }
    out
}

#[cfg(not(windows))]
pub fn monitor_device_for_hwnd(_hwnd_raw: isize) -> Option<String> {
    None
}

#[cfg(not(windows))]
pub fn find_live_game_window(_ctx: &AppContext) -> Option<LiveWindowInfo> {
    None
}

#[cfg(not(windows))]
pub fn spawn_launch_monitor_watcher(
    _launched_pid: u32,
    _watched_process_name: String,
    _target_device: String,
    _locks: Arc<LockMonitor>,
    _emitter: EventEmitter,
) {
}

#[cfg(not(windows))]
fn move_hwnd_to_monitor(
    _hwnd_raw: isize,
    _target: &MonitorInfo,
    _is_game_window: bool,
    _no_activate: bool,
) -> ApiResult<MoveWindowOutcome> {
    Err(ApiError::validation(
        "Programmatic window snapping across monitors is not supported on Linux Wayland/X11 — move the window using your compositor shortcut.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::prefs::LauncherPrefs;
    use tempfile::TempDir;

    fn sample_monitors() -> Vec<MonitorInfo> {
        vec![
            MonitorInfo {
                index: 0,
                device_name: r"\\.\DISPLAY1".to_string(),
                friendly_name: "Primary 1440p OLED".to_string(),
                adapter_name: "RTX 4090".to_string(),
                is_primary: true,
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                work_x: 0,
                work_y: 0,
                work_width: 2560,
                work_height: 1400,
                refresh_hz: 240,
                bits_per_pel: 32,
                is_launcher_current: true,
            },
            MonitorInfo {
                index: 1,
                device_name: r"\\.\DISPLAY2".to_string(),
                friendly_name: "Left 1080p Side".to_string(),
                adapter_name: "RTX 4090".to_string(),
                is_primary: false,
                x: -1920,
                y: 180,
                width: 1920,
                height: 1080,
                work_x: -1920,
                work_y: 180,
                work_width: 1920,
                work_height: 1040,
                refresh_hz: 144,
                bits_per_pel: 32,
                is_launcher_current: false,
            },
            MonitorInfo {
                index: 2,
                device_name: r"\\.\DISPLAY3".to_string(),
                friendly_name: "Right 4K TV".to_string(),
                adapter_name: "RTX 4090".to_string(),
                is_primary: false,
                x: 2560,
                y: 0,
                width: 3840,
                height: 2160,
                work_x: 2560,
                work_y: 0,
                work_width: 3840,
                work_height: 2120,
                refresh_hz: 120,
                bits_per_pel: 32,
                is_launcher_current: false,
            },
        ]
    }

    #[test]
    fn monitor_cycling_wraps_around_cleanly() {
        let mons = sample_monitors();

        // Starting from None (Primary = DISPLAY1) -> DISPLAY2 -> DISPLAY3 -> wraps to DISPLAY1
        let m1 = cycle_next_monitor(&mons, None).unwrap();
        assert_eq!(m1.device_name, r"\\.\DISPLAY2");

        let m2 = cycle_next_monitor(&mons, Some(r"\\.\DISPLAY2")).unwrap();
        assert_eq!(m2.device_name, r"\\.\DISPLAY3");

        let m3 = cycle_next_monitor(&mons, Some(r"\\.\DISPLAY3")).unwrap();
        assert_eq!(m3.device_name, r"\\.\DISPLAY1");

        // Unknown / disconnected monitor falls back to primary (index 0) and cycles to index 1
        let fallback = cycle_next_monitor(&mons, Some(r"\\.\DISPLAY99")).unwrap();
        assert_eq!(fallback.device_name, r"\\.\DISPLAY2");

        // Single-monitor wrap-around stays on index 0 cleanly
        let single = vec![mons[0].clone()];
        assert_eq!(
            cycle_next_monitor(&single, None).unwrap().device_name,
            r"\\.\DISPLAY1"
        );
    }

    #[test]
    fn target_rect_handles_borderless_windowed_and_negative_coordinates() {
        let mons = sample_monitors();
        let left_mon = &mons[1]; // x = -1920, y = 180, 1920x1080, work 1920x1040
        let right_4k = &mons[2]; // x = 2560, y = 0, 3840x2160, work 3840x2120

        // 1. Borderless on left-of-primary negative-X monitor uses full rcMonitor
        let cur = RectI32 {
            x: 0,
            y: 0,
            width: 2560,
            height: 1440,
        };
        let b_rect = compute_game_target_rect(cur, true, left_mon);
        assert_eq!(
            b_rect,
            RectI32 {
                x: -1920,
                y: 180,
                width: 1920,
                height: 1080,
            }
        );

        // 2. Windowed 2560x1440 moved onto smaller 1920x1040 work area scales aspect-preserving & centers
        let w_rect = compute_game_target_rect(cur, false, left_mon);
        assert!(w_rect.width <= left_mon.work_width);
        assert!(w_rect.height <= left_mon.work_height);
        assert_eq!(w_rect.height, 1040);
        // 2560 * 1040 / 1440 = 1848
        assert_eq!(w_rect.width, 1848);
        assert_eq!(w_rect.x, -1920 + (1920 - 1848) / 2);
        assert_eq!(w_rect.y, 180);

        // 3. Windowed 1280x720 moved onto larger 4K monitor keeps exact size & centers in rcWork
        let small = RectI32 {
            x: 100,
            y: 100,
            width: 1280,
            height: 720,
        };
        let big_rect = compute_game_target_rect(small, false, right_4k);
        assert_eq!(big_rect.width, 1280);
        assert_eq!(big_rect.height, 720);
        assert_eq!(big_rect.x, 2560 + (3840 - 1280) / 2);
        assert_eq!(big_rect.y, (2120 - 720) / 2);

        // 4. Launcher window clamped cleanly when moving from large monitor to smaller negative-X monitor
        let launcher_cur = RectI32 {
            x: 200,
            y: 100,
            width: 2100,
            height: 1200,
        };
        let l_rect = compute_launcher_target_rect(launcher_cur, left_mon);
        assert_eq!(l_rect.width, 1920 - 24);
        assert_eq!(l_rect.height, 1040 - 24);
        assert_eq!(l_rect.x, -1920 + 12);
        assert_eq!(l_rect.y, 180 + 12);
    }

    #[test]
    fn launcher_prefs_round_trip_and_backwards_compatibility() {
        // Legacy launcher-prefs.json without target_game_monitor deserializes cleanly to None!
        let legacy_json = r#"{
            "schema": "gta6hust.launcher_prefs.v1",
            "env_overrides": { "LARP_FPS": "120" },
            "lock_larp_rr_env": false,
            "graphics_presets": [],
            "ui": {}
        }"#;
        let parsed: LauncherPrefs = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(parsed.target_game_monitor, None);
        assert_eq!(parsed.env_overrides.get("LARP_FPS").map(String::as_str), Some("120"));

        // New field round-trips accurately
        let mut updated = parsed.clone();
        updated.target_game_monitor = Some(r"\\.\DISPLAY2".to_string());
        let serialized = serde_json::to_string_pretty(&updated).unwrap();
        let reparsed: LauncherPrefs = serde_json::from_str(&serialized).unwrap();
        assert_eq!(
            reparsed.target_game_monitor.as_deref(),
            Some(r"\\.\DISPLAY2")
        );
    }

    #[cfg(windows)]
    #[test]
    fn live_win32_monitors_list_and_set_game_monitor_work_in_temp_root() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        std::fs::create_dir_all(&root).unwrap();
        let ctx = AppContext::new_for_test(root);

        let list = handle("list", json!({}), &ctx).unwrap();
        let monitors = list["monitors"].as_array().expect("monitors must be an array");
        assert!(!monitors.is_empty(), "Win32 must report at least one display");
        assert_eq!(list["count"].as_u64().unwrap() as usize, monitors.len());
        assert_eq!(list["native_env_support"]["supported"], false);
        assert_eq!(list["native_env_support"]["strategy"], "win32_window_placement");

        let first_dev = monitors[0]["device_name"].as_str().unwrap().to_string();
        assert!(monitors[0]["width"].as_i64().unwrap() > 0);
        assert!(monitors[0]["height"].as_i64().unwrap() > 0);

        // Set explicit connected monitor (allowed even while game is locked!)
        ctx.locks.set_test_locked(true, true, false);
        let set_res = handle(
            "set_game_monitor",
            json!({ "device_name": first_dev }),
            &ctx,
        )
        .unwrap();
        assert_eq!(set_res["target_game_monitor"], first_dev);

        // Reject unknown monitor cleanly
        let bad = handle(
            "set_game_monitor",
            json!({ "device_name": r"\\.\DISPLAY_DOES_NOT_EXIST_99" }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(bad.code, crate::ipc::protocol::ErrorCode::Validation);

        // Reset to Primary via null / "primary"
        let reset = handle(
            "set_game_monitor",
            json!({ "device_name": "primary" }),
            &ctx,
        )
        .unwrap();
        assert!(reset["target_game_monitor"].is_null());
        assert!(reset["effective_target_device"].is_string());

        // Swap cycles cleanly without panicking even on single-monitor machines
        let swapped = handle("swap_game_monitor", json!({ "also_move_live": false }), &ctx).unwrap();
        assert!(swapped["swapped_to"].is_string());
    }

    #[test]
    fn xrandr_parser_handles_multi_monitor_primary_negative_offsets_and_hz() {
        let sample = "\
Screen 0: minimum 320 x 200, current 6400 x 2160, maximum 16384 x 16384
HDMI-1 connected 1920x1080-1920+180 (normal left inverted right x axis y axis) 527mm x 296mm
   1920x1080     60.00 + 143.99*  120.00
DP-1 connected primary 2560x1440+0+0 (normal left inverted right x axis y axis) 597mm x 336mm
   2560x1440    239.96*+ 144.00   60.00
DP-2 disconnected (normal left inverted right x axis y axis)
DP-3 connected 3840x2160+2560+0 (normal left inverted right x axis y axis) 698mm x 393mm
   3840x2160    119.88*+  60.00
";
        let mons = parse_xrandr_output(sample);
        assert_eq!(mons.len(), 3);
        // Primary comes first (#0)
        assert_eq!(mons[0].device_name, "DP-1");
        assert!(mons[0].is_primary);
        assert_eq!((mons[0].width, mons[0].height, mons[0].refresh_hz), (2560, 1440, 240));
        // Left negative-X monitor comes next (#1)
        assert_eq!(mons[1].device_name, "HDMI-1");
        assert_eq!((mons[1].x, mons[1].y, mons[1].refresh_hz), (-1920, 180, 144));
        // Right 4K monitor (#2)
        assert_eq!(mons[2].device_name, "DP-3");
        assert_eq!((mons[2].x, mons[2].width, mons[2].refresh_hz), (2560, 3840, 120));
    }

    #[cfg(not(windows))]
    #[test]
    fn linux_monitors_list_payload_works_in_headless_temp_root() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        std::fs::create_dir_all(&root).unwrap();
        let ctx = AppContext::new_for_test(root);

        let list = handle("list", json!({}), &ctx).unwrap();
        assert!(list["monitors"].is_array());
        assert_eq!(list["native_env_support"]["supported"], false);
        assert_eq!(list["native_env_support"]["strategy"], "linux_xrandr_wayland");
    }
}
