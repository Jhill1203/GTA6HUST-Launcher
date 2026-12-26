#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod core;
pub mod host;
pub mod ipc;
pub mod native_ui;
pub mod services;

use crate::core::locks;
use crate::core::paths::LauncherPaths;
use crate::host::window;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{EventEmitter, HostEvent};
use crate::native_ui::bridge::RpcClient;
use crate::native_ui::state::Route;
use crate::native_ui::{LauncherApp, ScreenshotJob};
use crossbeam_channel::unbounded;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Default)]
struct CliArgs {
    root: Option<PathBuf>,
    screenshot_view: Option<String>,
    screenshot_out: Option<PathBuf>,
    screenshot_size: Option<(u32, u32)>,
    screenshot_state: Option<String>,
}

fn parse_cli_args() -> CliArgs {
    let mut args = CliArgs::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        if arg == "--root" {
            if let Some(val) = it.next() {
                args.root = Some(PathBuf::from(val));
            }
        } else if let Some(val) = arg.strip_prefix("--root=") {
            args.root = Some(PathBuf::from(val));
        } else if arg == "--screenshot-view" {
            args.screenshot_view = it.next();
        } else if let Some(val) = arg.strip_prefix("--screenshot-view=") {
            args.screenshot_view = Some(val.to_string());
        } else if arg == "--screenshot-out" {
            if let Some(val) = it.next() {
                args.screenshot_out = Some(PathBuf::from(val));
            }
        } else if let Some(val) = arg.strip_prefix("--screenshot-out=") {
            args.screenshot_out = Some(PathBuf::from(val));
        } else if arg == "--screenshot-size" {
            if let Some(val) = it.next() {
                args.screenshot_size = parse_size_wh(&val);
            }
        } else if let Some(val) = arg.strip_prefix("--screenshot-size=") {
            args.screenshot_size = parse_size_wh(val);
        } else if arg == "--screenshot-state" {
            args.screenshot_state = it.next();
        } else if let Some(val) = arg.strip_prefix("--screenshot-state=") {
            args.screenshot_state = Some(val.to_string());
        }
    }
    args
}

fn parse_size_wh(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.split_once('x').or_else(|| s.split_once('X'))?;
    let w = w.trim().parse::<u32>().ok()?.clamp(640, 3840);
    let h = h.trim().parse::<u32>().ok()?.clamp(480, 2160);
    Some((w, h))
}

fn main() -> anyhow::Result<()> {
    let cli = parse_cli_args();
    let root = cli.root.unwrap_or_else(LauncherPaths::resolve_default_root);
    let paths = LauncherPaths::new(root, None);

    let screenshot_job = cli.screenshot_view.map(|view_str| {
        let route = Route::from_str_opt(&view_str).unwrap_or(Route::Home);
        let (width, height) = cli.screenshot_size.unwrap_or((1280, 800));
        let out_path = cli
            .screenshot_out
            .unwrap_or_else(|| std::env::temp_dir().join(format!("gta6hust-{view_str}.png")));
        ScreenshotJob {
            view: route,
            out_path,
            width,
            height,
            state: cli.screenshot_state,
        }
    });

    let (host_tx, host_rx) = unbounded::<HostEvent>();
    let emitter = EventEmitter::new(host_tx);
    let app_ctx = Arc::new(AppContext::new(paths, emitter.clone(), false));

    // Reconcile any interrupted Full Vanilla bypass (no-op if crash-recovery.json is absent).
    if let Ok(Some(note)) = locks::reconcile_crash_recovery(&app_ctx.paths) {
        *app_ctx.crash_recovery_note.lock().unwrap() = Some(note);
    }

    // Initial read-only snapshot + adaptive 2000ms idle / 500ms active lock monitor
    // + zero-idle-CPU PortWatch VI daily background scheduler (never during screenshot QA).
    app_ctx.locks.refresh_now();
    if screenshot_job.is_none() {
        app_ctx.locks.start_background_poll(emitter);
        app_ctx.portwatch_scheduler.start(Arc::clone(&app_ctx));
    }

    let rpc = Arc::new(RpcClient::start(Arc::clone(&app_ctx), 4));

    let initial_size = if let Some(ref sc) = screenshot_job {
        [sc.width as f32, sc.height as f32]
    } else {
        window::clamp_initial_size_for_primary_monitor(
            window::DEFAULT_LOGICAL_WIDTH,
            window::DEFAULT_LOGICAL_HEIGHT,
        )
    };
    let min_size = [
        window::MIN_LOGICAL_WIDTH.min(initial_size[0]),
        window::MIN_LOGICAL_HEIGHT.min(initial_size[1]),
    ];

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Grand Theft Auto VI — Hustler Launcher")
        .with_inner_size(initial_size)
        .with_min_inner_size(min_size)
        .with_drag_and_drop(true);

    if let Some(icon) = window::extract_window_icon_from_ico(include_bytes!("../assets/icon.ico")) {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let native_options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        "Grand Theft Auto VI — Hustler Launcher",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(LauncherApp::new(
                cc,
                app_ctx,
                rpc,
                host_rx,
                screenshot_job,
            )))
        }),
    )
    .map_err(|e| anyhow::anyhow!("eframe native host failed: {e}"))?;

    Ok(())
}
