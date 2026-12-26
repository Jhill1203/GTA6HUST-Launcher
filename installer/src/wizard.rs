use crate::cli::{CliArgs, Mode};
use crate::engine::{
    self, InstallProgress, InstallReport, InstallRequest, UninstallReport, UninstallRequest,
};
use crate::payload::{self, APP_DISPLAY_NAME, APP_VERSION, ICON_ICO_BYTES, LICENSE_TEXT};
use crate::shortcuts;
use crate::theme;
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, TextureHandle, Vec2};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

const WINDOW_W: f32 = 780.0;
const WINDOW_H: f32 = 540.0;
const RAIL_W: f32 = 204.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WizardStep {
    Welcome,
    License,
    Destination,
    Installing,
    Complete,
    UninstallConfirm,
    Uninstalling,
    UninstallComplete,
}

enum WorkerEvent {
    Progress(InstallProgress),
    InstallDone(Result<InstallReport, String>),
    UninstallDone(Result<UninstallReport, String>),
}

struct SetupWizardApp {
    args: CliArgs,
    step: WizardStep,
    accepted_license: bool,
    install_dir_text: String,
    existing_install_dir: Option<PathBuf>,
    create_desktop_shortcut: bool,
    create_start_menu_shortcut: bool,
    launch_after_install: bool,
    validation_error: Option<String>,
    progress_fraction: f32,
    progress_log: Vec<String>,
    worker_rx: Option<Receiver<WorkerEvent>>,
    install_report: Option<InstallReport>,
    uninstall_report: Option<UninstallReport>,
    fatal_error: Option<String>,
    badge_texture: Option<TextureHandle>,
    titlebar_applied: bool,
    screenshot_frames_waited: u8,
    screenshot_requested: bool,
    screenshot_done: Arc<AtomicBool>,
}

impl SetupWizardApp {
    fn new(cc: &eframe::CreationContext<'_>, args: CliArgs) -> Self {
        theme::register_windows_fonts(&cc.egui_ctx);
        theme::apply_vice_noir_theme(&cc.egui_ctx);

        let badge_texture = theme::extract_badge_image_from_ico(ICON_ICO_BYTES).map(|img| {
            cc.egui_ctx
                .load_texture("setup_vi_badge", img, egui::TextureOptions::LINEAR)
        });

        let existing_install_dir = if args.skip_registry {
            None
        } else {
            engine::detect_existing_install_dir(args.registry_subkey_override.as_deref())
        };

        let initial_dir = args
            .install_dir
            .clone()
            .or_else(|| existing_install_dir.clone())
            .unwrap_or_else(shortcuts::default_install_dir);

        let mut step = match args.mode {
            Mode::Uninstall => WizardStep::UninstallConfirm,
            _ => WizardStep::Welcome,
        };

        let mut accepted_license = false;
        let mut install_report = None;
        if let Some(ss) = args.screenshot_step.as_deref() {
            match ss.to_ascii_lowercase().as_str() {
                "welcome" => step = WizardStep::Welcome,
                "license" => step = WizardStep::License,
                "options" | "destination" => {
                    accepted_license = true;
                    step = WizardStep::Destination;
                }
                "complete" => {
                    accepted_license = true;
                    step = WizardStep::Complete;
                    install_report = Some(InstallReport {
                        install_dir: initial_dir.clone(),
                        launcher_exe: initial_dir.join(payload::APP_EXE_NAME),
                        uninstaller_exe: initial_dir.join(payload::UNINSTALLER_EXE_NAME),
                        license_file: initial_dir.join(payload::LICENSE_FILE_NAME),
                        manifest_file: initial_dir.join(engine::INSTALL_MANIFEST_NAME),
                        shortcuts_created: vec![
                            shortcuts::default_desktop_dir().join(engine::DESKTOP_SHORTCUT_NAME),
                        ],
                        registry_subkey_written: Some(
                            crate::registry::DEFAULT_UNINSTALL_SUBKEY.to_owned(),
                        ),
                        launcher_sha256: "e3b0c44298fc1c149afbf4c8996fb924".to_owned(),
                        total_bytes: 16 * 1024 * 1024,
                        is_dev_stub: !payload::PAYLOAD_EMBEDDED,
                    });
                }
                "uninstall" => step = WizardStep::UninstallConfirm,
                _ => {}
            }
        }

        Self {
            create_desktop_shortcut: args.create_desktop_shortcut,
            create_start_menu_shortcut: args.create_start_menu_shortcut,
            launch_after_install: true,
            args,
            step,
            accepted_license,
            install_dir_text: initial_dir.to_string_lossy().to_string(),
            existing_install_dir,
            validation_error: None,
            progress_fraction: 0.0,
            progress_log: Vec::new(),
            worker_rx: None,
            install_report,
            uninstall_report: None,
            fatal_error: None,
            badge_texture,
            titlebar_applied: false,
            screenshot_frames_waited: 0,
            screenshot_requested: false,
            screenshot_done: Arc::new(AtomicBool::new(false)),
        }
    }

    fn start_install(&mut self, ctx: &egui::Context) {
        let dir = match engine::validate_install_dir(&PathBuf::from(&self.install_dir_text)) {
            Ok(d) => d,
            Err(err) => {
                self.validation_error = Some(err);
                return;
            }
        };
        self.validation_error = None;
        self.fatal_error = None;
        self.progress_fraction = 0.02;
        self.progress_log.clear();
        self.step = WizardStep::Installing;

        let req = InstallRequest {
            install_dir: dir,
            payload_path: self.args.payload_path.clone(),
            create_desktop_shortcut: self.create_desktop_shortcut,
            create_start_menu_shortcut: self.create_start_menu_shortcut,
            desktop_dir_override: self.args.desktop_dir_override.clone(),
            start_menu_dir_override: self.args.start_menu_dir_override.clone(),
            registry_subkey_override: self.args.registry_subkey_override.clone(),
            skip_registry: self.args.skip_registry,
        };

        let (tx, rx) = mpsc::channel::<WorkerEvent>();
        self.worker_rx = Some(rx);
        let egui_ctx = ctx.clone();

        thread::spawn(move || {
            let result = engine::perform_install(&req, |prog| {
                let _ = tx.send(WorkerEvent::Progress(prog));
                egui_ctx.request_repaint();
            });
            let _ = tx.send(WorkerEvent::InstallDone(result));
            egui_ctx.request_repaint();
        });
    }

    fn start_uninstall(&mut self, ctx: &egui::Context) {
        self.fatal_error = None;
        self.progress_fraction = 0.05;
        self.progress_log.clear();
        self.step = WizardStep::Uninstalling;

        let req = UninstallRequest {
            install_dir: Some(PathBuf::from(&self.install_dir_text)),
            desktop_dir_override: self.args.desktop_dir_override.clone(),
            start_menu_dir_override: self.args.start_menu_dir_override.clone(),
            registry_subkey_override: self.args.registry_subkey_override.clone(),
            skip_registry: self.args.skip_registry,
            no_self_delete: self.args.no_self_delete,
        };

        let (tx, rx) = mpsc::channel::<WorkerEvent>();
        self.worker_rx = Some(rx);
        let egui_ctx = ctx.clone();

        thread::spawn(move || {
            let result = engine::perform_uninstall(&req, |prog| {
                let _ = tx.send(WorkerEvent::Progress(prog));
                egui_ctx.request_repaint();
            });
            let _ = tx.send(WorkerEvent::UninstallDone(result));
            egui_ctx.request_repaint();
        });
    }

    fn poll_worker(&mut self) {
        let mut finished = false;
        if let Some(rx) = &self.worker_rx {
            while let Ok(evt) = rx.try_recv() {
                match evt {
                    WorkerEvent::Progress(p) => {
                        self.progress_fraction = p.fraction;
                        self.progress_log.push(p.message);
                    }
                    WorkerEvent::InstallDone(res) => {
                        finished = true;
                        match res {
                            Ok(report) => {
                                self.progress_fraction = 1.0;
                                self.install_report = Some(report);
                                self.step = WizardStep::Complete;
                            }
                            Err(err) => {
                                self.fatal_error = Some(err);
                                self.step = WizardStep::Complete;
                            }
                        }
                    }
                    WorkerEvent::UninstallDone(res) => {
                        finished = true;
                        match res {
                            Ok(report) => {
                                self.progress_fraction = 1.0;
                                self.uninstall_report = Some(report);
                                self.step = WizardStep::UninstallComplete;
                            }
                            Err(err) => {
                                self.fatal_error = Some(err);
                                self.step = WizardStep::UninstallComplete;
                            }
                        }
                    }
                }
            }
        }
        if finished {
            self.worker_rx = None;
        }
    }

    fn handle_screenshot_capture(&mut self, ctx: &egui::Context) {
        let Some(out_path) = self.args.screenshot_out.clone() else {
            return;
        };
        if self.screenshot_done.load(Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if !self.screenshot_requested {
            self.screenshot_frames_waited = self.screenshot_frames_waited.saturating_add(1);
            if self.screenshot_frames_waited >= 5 {
                self.screenshot_requested = true;
                let done_flag = Arc::clone(&self.screenshot_done);
                let egui_ctx = ctx.clone();
                ctx.request_screenshot(move |img| {
                    let w = img.width() as u32;
                    let h = img.height() as u32;
                    if let Some(parent) = out_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = image::save_buffer(
                        &out_path,
                        img.as_raw(),
                        w,
                        h,
                        image::ColorType::Rgba8,
                    );
                    done_flag.store(true, Ordering::SeqCst);
                    egui_ctx.request_repaint();
                });
            }
            ctx.request_repaint_after(Duration::from_millis(60));
        } else {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    fn render_rail(&self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                if let Some(tex) = &self.badge_texture {
                    ui.add(
                        egui::Image::new(tex)
                            .fit_to_exact_size(Vec2::new(42.0, 42.0))
                            .corner_radius(CornerRadius::same(8)),
                    );
                }
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("GTA6HUST")
                            .font(theme::font_semibold(16.0))
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new("LAUNCHER SETUP")
                            .font(theme::font_semibold(10.5))
                            .color(theme::ACCENT_PINK),
                    );
                });
            });

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                Frame::new()
                    .fill(theme::BG_SURFACE_2)
                    .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("v{APP_VERSION} • Per-User"))
                                .font(theme::font_semibold(10.5))
                                .color(theme::ACCENT_TEAL),
                        );
                    });
            });

            ui.add_space(22.0);
            let is_uninstall = matches!(
                self.step,
                WizardStep::UninstallConfirm
                    | WizardStep::Uninstalling
                    | WizardStep::UninstallComplete
            );

            if is_uninstall {
                let steps = [
                    (1, "Confirm Removal", WizardStep::UninstallConfirm),
                    (2, "Uninstalling", WizardStep::Uninstalling),
                    (3, "Finished", WizardStep::UninstallComplete),
                ];
                for (num, title, s) in steps {
                    render_rail_step(ui, num, title, self.step == s, step_index(self.step) > step_index(s));
                }
            } else {
                let steps = [
                    (1, "Welcome", WizardStep::Welcome),
                    (2, "License (MITNC-1.0)", WizardStep::License),
                    (3, "Destination & Options", WizardStep::Destination),
                    (4, "Installing", WizardStep::Installing),
                    (5, "Finish", WizardStep::Complete),
                ];
                for (num, title, s) in steps {
                    render_rail_step(ui, num, title, self.step == s, step_index(self.step) > step_index(s));
                }
            }

            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            RichText::new("Zero UAC • Zero WebView2")
                                .font(theme::font_body(10.5))
                                .color(theme::TEXT_MUTED),
                        );
                        ui.label(
                            RichText::new("Pure Native Rust GPU")
                                .font(theme::font_body(10.5))
                                .color(theme::TEXT_MUTED),
                        );
                    });
                });
            });
        });
    }

    fn render_welcome(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new(format!("Welcome to {APP_DISPLAY_NAME} Setup"))
                .font(theme::font_semibold(22.0))
                .color(theme::TEXT_PRIMARY),
        );
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "This wizard installs GTA6HUST Launcher v{APP_VERSION} for your Windows user account — no Administrator elevation or UAC prompt required."
            ))
            .color(theme::TEXT_SECONDARY),
        );
        ui.add_space(14.0);

        if let Some(existing) = &self.existing_install_dir {
            Frame::new()
                .fill(theme::with_alpha(theme::ACCENT_TEAL, 20))
                .stroke(Stroke::new(1.0, theme::with_alpha(theme::ACCENT_TEAL, 110)))
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Existing installation detected — Upgrade in place")
                            .font(theme::font_semibold(12.5))
                            .color(theme::ACCENT_TEAL),
                    );
                    ui.label(
                        RichText::new(format!("Current path: {}", existing.display()))
                            .font(theme::font_mono(11.5))
                            .color(theme::TEXT_SECONDARY),
                    );
                });
            ui.add_space(12.0);
        }

        Frame::new()
            .fill(theme::BG_SURFACE_1)
            .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(theme::RADIUS_MD))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("What this installer sets up")
                        .font(theme::font_semibold(13.5))
                        .color(theme::ACCENT_GOLD),
                );
                ui.add_space(6.0);
                for (bullet, desc) in [
                    (
                        "Per-User Install",
                        "Installs to %LOCALAPPDATA%\\Programs\\GTA6HUST-Launcher or directly into your chosen GTA6HUST port folder.",
                    ),
                    (
                        "Real Windows Shortcuts",
                        "Optional Desktop and Start Menu shortcuts with Vice-Noir icon.",
                    ),
                    (
                        "Clean Windows Apps Uninstall",
                        "Registers under HKCU Settings -> Apps; uninstalling never deletes your game files, saves, or mods.",
                    ),
                    (
                        "100% Pure Native Rust",
                        "Standalone GPU binary with zero WebView2, Chromium, or Node.js runtime bloat.",
                    ),
                ] {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("●  {bullet}:"))
                                .font(theme::font_semibold(12.5))
                                .color(theme::ACCENT_PINK),
                        );
                        ui.label(RichText::new(desc).color(theme::TEXT_SECONDARY));
                    });
                    ui.add_space(4.0);
                }
            });

        ui.add_space(10.0);
        let (payload_desc, _) =
            payload::describe_available_payload(self.args.payload_path.as_deref());
        ui.label(
            RichText::new(format!("Payload: {payload_desc}"))
                .font(theme::font_body(11.5))
                .color(theme::TEXT_MUTED),
        );
    }

    fn render_license(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("License Agreement — MITNC-1.0")
                .font(theme::font_semibold(20.0))
                .color(theme::TEXT_PRIMARY),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Please review the MIT + NO CLAUDE License (MITNC-1.0) before continuing.",
            )
            .color(theme::TEXT_SECONDARY),
        );
        ui.add_space(10.0);

        Frame::new()
            .fill(theme::BG_INPUT)
            .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(285.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(LICENSE_TEXT)
                                    .font(theme::font_mono(11.0))
                                    .color(theme::TEXT_SECONDARY),
                            )
                            .wrap(),
                        );
                    });
            });

        ui.add_space(10.0);
        ui.checkbox(
            &mut self.accepted_license,
            RichText::new("I have read and accept the MIT + NO CLAUDE License (MITNC-1.0)")
                .font(theme::font_semibold(13.0))
                .color(theme::TEXT_PRIMARY),
        );
    }

    fn render_destination(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("Choose Install Location & Options")
                .font(theme::font_semibold(20.0))
                .color(theme::TEXT_PRIMARY),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Install to the per-user Programs folder, or browse directly to your GTA6HUST port folder (e.g. H:\\GTA6HUST).",
            )
            .color(theme::TEXT_SECONDARY),
        );
        ui.add_space(12.0);

        Frame::new()
            .fill(theme::BG_SURFACE_1)
            .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(theme::RADIUS_MD))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("Destination Folder")
                        .font(theme::font_semibold(13.0))
                        .color(theme::ACCENT_TEAL),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let edit = egui::TextEdit::singleline(&mut self.install_dir_text)
                        .desired_width((ui.available_width() - 156.0).max(200.0))
                        .font(theme::font_mono(11.0));
                    if ui.add(edit).changed() {
                        self.validation_error = None;
                    }
                    if ui.button("Browse...").clicked() {
                        let start = PathBuf::from(&self.install_dir_text);
                        let mut dlg = rfd::FileDialog::new()
                            .set_title("Select GTA6HUST Launcher Install Folder");
                        if start.is_dir() {
                            dlg = dlg.set_directory(&start);
                        }
                        if let Some(picked) = dlg.pick_folder() {
                            self.install_dir_text = picked.to_string_lossy().to_string();
                            self.validation_error = None;
                        }
                    }
                    if ui.button("Default").clicked() {
                        self.install_dir_text =
                            shortcuts::default_install_dir().to_string_lossy().to_string();
                        self.validation_error = None;
                    }
                });

                if let Some(err) = &self.validation_error {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(err)
                            .font(theme::font_semibold(12.0))
                            .color(theme::ACCENT_CRIMSON),
                    );
                }
            });

        ui.add_space(12.0);

        Frame::new()
            .fill(theme::BG_SURFACE_1)
            .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(theme::RADIUS_MD))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("Shortcuts & Post-Install")
                        .font(theme::font_semibold(13.0))
                        .color(theme::ACCENT_GOLD),
                );
                ui.add_space(6.0);
                ui.checkbox(
                    &mut self.create_desktop_shortcut,
                    "Create Desktop Shortcut (GTA6HUST Launcher)",
                );
                ui.checkbox(
                    &mut self.create_start_menu_shortcut,
                    "Create Start Menu Shortcuts (Launcher & Uninstaller)",
                );
                ui.checkbox(
                    &mut self.launch_after_install,
                    "Launch GTA6HUST Launcher when setup finishes",
                );
            });

        ui.add_space(10.0);
        let (payload_desc, raw_bytes) =
            payload::describe_available_payload(self.args.payload_path.as_deref());
        let est_mb = (raw_bytes as f64 / (1024.0 * 1024.0)).max(0.1);
        ui.label(
            RichText::new(format!(
                "Estimated install size: ~{est_mb:.1} MB (+ uninstaller)  •  {payload_desc}"
            ))
            .font(theme::font_body(11.5))
            .color(theme::TEXT_MUTED),
        );
    }

    fn render_installing(&self, ui: &mut egui::Ui, title: &str) {
        ui.label(
            RichText::new(title)
                .font(theme::font_semibold(20.0))
                .color(theme::TEXT_PRIMARY),
        );
        ui.add_space(10.0);

        let bar = egui::ProgressBar::new(self.progress_fraction.clamp(0.0, 1.0))
            .desired_height(18.0)
            .fill(theme::ACCENT_PINK)
            .show_percentage();
        ui.add(bar);
        ui.add_space(12.0);

        Frame::new()
            .fill(theme::BG_INPUT)
            .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(260.0)
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for line in &self.progress_log {
                            ui.label(
                                RichText::new(format!(">  {line}"))
                                    .font(theme::font_mono(11.5))
                                    .color(theme::TEXT_SECONDARY),
                            );
                        }
                    });
            });
    }

    fn render_complete(&mut self, ui: &mut egui::Ui) {
        if let Some(err) = &self.fatal_error {
            ui.label(
                RichText::new("Installation Failed")
                    .font(theme::font_semibold(20.0))
                    .color(theme::ACCENT_CRIMSON),
            );
            ui.add_space(10.0);
            Frame::new()
                .fill(theme::with_alpha(theme::ACCENT_CRIMSON, 24))
                .stroke(Stroke::new(1.0, theme::ACCENT_CRIMSON))
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(err)
                            .font(theme::font_mono(12.0))
                            .color(theme::TEXT_PRIMARY),
                    );
                });
            return;
        }

        ui.label(
            RichText::new(format!("{APP_DISPLAY_NAME} v{APP_VERSION} Installed"))
                .font(theme::font_semibold(22.0))
                .color(theme::ACCENT_MINT),
        );
        ui.add_space(6.0);
        ui.label(
            RichText::new("GTA6HUST Launcher is ready to use and registered cleanly in Windows Settings -> Apps.")
                .color(theme::TEXT_SECONDARY),
        );
        ui.add_space(14.0);

        if let Some(report) = &self.install_report {
            Frame::new()
                .fill(theme::BG_SURFACE_1)
                .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    summary_row(ui, "Install Folder", &report.install_dir.to_string_lossy());
                    summary_row(ui, "Executable", &report.launcher_exe.to_string_lossy());
                    summary_row(ui, "Uninstaller", &report.uninstaller_exe.to_string_lossy());
                    summary_row(ui, "License", &report.license_file.to_string_lossy());
                    summary_row(
                        ui,
                        "Installed Footprint",
                        &format!(
                            "{:.2} MB ({} shortcut(s))",
                            report.total_bytes as f64 / (1024.0 * 1024.0),
                            report.shortcuts_created.len()
                        ),
                    );
                    summary_row(
                        ui,
                        "Windows Apps Entry",
                        if report.registry_subkey_written.is_some() {
                            "Registered (HKCU — Per-User)"
                        } else {
                            "Skipped"
                        },
                    );
                    summary_row(
                        ui,
                        "Payload SHA-256",
                        &report.launcher_sha256[..report.launcher_sha256.len().min(32)],
                    );
                });

            if report.is_dev_stub {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(
                        "Note: Development stub payload was installed (rebuild Setup with GTA6HUST_PAYLOAD_EXE for release).",
                    )
                    .font(theme::font_body(11.5))
                    .color(theme::ACCENT_GOLD),
                );
            } else {
                ui.add_space(12.0);
                ui.checkbox(
                    &mut self.launch_after_install,
                    RichText::new("Launch GTA6HUST Launcher now")
                        .font(theme::font_semibold(13.0))
                        .color(theme::TEXT_PRIMARY),
                );
            }
        }
    }

    fn render_uninstall_confirm(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new(format!("Uninstall {APP_DISPLAY_NAME}"))
                .font(theme::font_semibold(22.0))
                .color(theme::TEXT_PRIMARY),
        );
        ui.add_space(6.0);
        ui.label(
            RichText::new("This removes GTA6HUST Launcher, its shortcuts, and its Windows Apps registration.")
                .color(theme::TEXT_SECONDARY),
        );
        ui.add_space(14.0);

        Frame::new()
            .fill(theme::BG_SURFACE_1)
            .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(theme::RADIUS_MD))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("Installation Folder to Remove")
                        .font(theme::font_semibold(13.0))
                        .color(theme::ACCENT_PINK),
                );
                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.install_dir_text)
                        .desired_width(ui.available_width())
                        .font(theme::font_mono(12.0)),
                );
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Safe Uninstall Guarantee")
                        .font(theme::font_semibold(12.5))
                        .color(theme::ACCENT_MINT),
                );
                ui.label(
                    RichText::new(
                        "Only installer-managed files (GTA6HUST-Launcher.exe, LICENSE.txt, uninstall.exe) and shortcuts are removed. Your GTA VI game files, saves, mods, and .launcher configs are never deleted.",
                    )
                    .color(theme::TEXT_SECONDARY),
                );
            });
    }

    fn render_uninstall_complete(&self, ui: &mut egui::Ui) {
        if let Some(err) = &self.fatal_error {
            ui.label(
                RichText::new("Uninstall Failed")
                    .font(theme::font_semibold(20.0))
                    .color(theme::ACCENT_CRIMSON),
            );
            ui.add_space(10.0);
            ui.label(RichText::new(err).color(theme::TEXT_PRIMARY));
            return;
        }

        ui.label(
            RichText::new(format!("{APP_DISPLAY_NAME} Removed"))
                .font(theme::font_semibold(22.0))
                .color(theme::ACCENT_MINT),
        );
        ui.add_space(8.0);
        if let Some(report) = &self.uninstall_report {
            Frame::new()
                .fill(theme::BG_SURFACE_1)
                .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    summary_row(ui, "Folder", &report.install_dir.to_string_lossy());
                    summary_row(
                        ui,
                        "Files Removed",
                        &format!("{} file(s)", report.files_removed.len()),
                    );
                    summary_row(
                        ui,
                        "Shortcuts Removed",
                        &format!("{} shortcut(s)", report.shortcuts_removed.len()),
                    );
                    summary_row(
                        ui,
                        "Windows Apps Entry",
                        if report.registry_removed {
                            "Removed"
                        } else {
                            "Not present"
                        },
                    );
                    if report.self_delete_scheduled {
                        summary_row(
                            ui,
                            "Uninstaller Cleanup",
                            "Scheduled automatically after window closes",
                        );
                    }
                });
        }
    }
}

impl eframe::App for SetupWizardApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.titlebar_applied {
            theme::apply_dark_vice_titlebar(frame);
            self.titlebar_applied = true;
        }

        self.poll_worker();
        self.handle_screenshot_capture(&ctx);

        egui::Panel::left("setup_rail")
            .exact_size(RAIL_W)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(theme::BG_RAIL)
                    .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE)),
            )
            .show(ui, |ui| {
                self.render_rail(ui);
            });

        egui::Panel::bottom("setup_footer")
            .exact_size(60.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(theme::BG_SURFACE_1)
                    .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
                    .inner_margin(Margin::symmetric(20, 12)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    match self.step {
                        WizardStep::Welcome => {
                            if ui.button("Cancel").clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::primary_cta_button(ui, "Next  >", true, 126.0).clicked() {
                                    self.step = WizardStep::License;
                                }
                            });
                        }
                        WizardStep::License => {
                            if ui.button("<  Back").clicked() {
                                self.step = WizardStep::Welcome;
                            }
                            if ui.button("Cancel").clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::primary_cta_button(
                                    ui,
                                    "I Agree  >",
                                    self.accepted_license,
                                    134.0,
                                )
                                .clicked()
                                {
                                    self.step = WizardStep::Destination;
                                }
                            });
                        }
                        WizardStep::Destination => {
                            if ui.button("<  Back").clicked() {
                                self.step = WizardStep::License;
                            }
                            if ui.button("Cancel").clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let label = if self.existing_install_dir.is_some() {
                                    "Upgrade Now"
                                } else {
                                    "Install Now"
                                };
                                if theme::primary_cta_button(ui, label, true, 138.0).clicked() {
                                    self.start_install(&ctx);
                                }
                            });
                        }
                        WizardStep::Installing | WizardStep::Uninstalling => {
                            ui.label(
                                RichText::new("Please wait while files are being updated...")
                                    .color(theme::TEXT_MUTED),
                            );
                        }
                        WizardStep::Complete => {
                            if self.fatal_error.is_some() && ui.button("<  Back").clicked() {
                                self.fatal_error = None;
                                self.step = WizardStep::Destination;
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::primary_cta_button(ui, "Finish", true, 126.0).clicked() {
                                    if self.fatal_error.is_none() && self.launch_after_install {
                                        if let Some(report) = &self.install_report {
                                            if !report.is_dev_stub {
                                                let _ = engine::launch_installed_launcher(
                                                    &report.install_dir,
                                                );
                                            }
                                        }
                                    }
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            });
                        }
                        WizardStep::UninstallConfirm => {
                            if ui.button("Cancel").clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::danger_cta_button(ui, "Uninstall", true, 134.0).clicked()
                                {
                                    self.start_uninstall(&ctx);
                                }
                            });
                        }
                        WizardStep::UninstallComplete => {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::primary_cta_button(ui, "Close", true, 126.0).clicked() {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            });
                        }
                    }
                });
            });

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::BG_CANVAS)
                    .inner_margin(Margin::symmetric(24, 20)),
            )
            .show(ui, |ui| match self.step {
                WizardStep::Welcome => self.render_welcome(ui),
                WizardStep::License => self.render_license(ui),
                WizardStep::Destination => self.render_destination(ui),
                WizardStep::Installing => {
                    self.render_installing(ui, "Installing GTA6HUST Launcher...");
                }
                WizardStep::Complete => self.render_complete(ui),
                WizardStep::UninstallConfirm => self.render_uninstall_confirm(ui),
                WizardStep::Uninstalling => {
                    self.render_installing(ui, "Uninstalling GTA6HUST Launcher...");
                }
                WizardStep::UninstallComplete => self.render_uninstall_complete(ui),
            });
    }
}

fn step_index(step: WizardStep) -> u8 {
    match step {
        WizardStep::Welcome => 1,
        WizardStep::License => 2,
        WizardStep::Destination => 3,
        WizardStep::Installing => 4,
        WizardStep::Complete => 5,
        WizardStep::UninstallConfirm => 1,
        WizardStep::Uninstalling => 2,
        WizardStep::UninstallComplete => 3,
    }
}

fn render_rail_step(ui: &mut egui::Ui, num: u8, title: &str, active: bool, completed: bool) {
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        let fill = if active {
            theme::with_alpha(theme::ACCENT_PINK, 36)
        } else {
            egui::Color32::TRANSPARENT
        };
        let stroke = if active {
            Stroke::new(1.0, theme::ACCENT_PINK)
        } else {
            Stroke::NONE
        };
        Frame::new()
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.set_min_width(RAIL_W - 44.0);
                ui.horizontal(|ui| {
                    if completed {
                        let (icon_rect, _) =
                            ui.allocate_exact_size(Vec2::new(16.0, 16.0), egui::Sense::hover());
                        let p = ui.painter();
                        p.circle_filled(
                            icon_rect.center(),
                            7.0,
                            theme::with_alpha(theme::ACCENT_MINT, 38),
                        );
                        p.circle_stroke(
                            icon_rect.center(),
                            7.0,
                            Stroke::new(1.0, theme::ACCENT_MINT),
                        );
                        let c = icon_rect.center();
                        let stroke = Stroke::new(1.8, theme::ACCENT_MINT);
                        p.line_segment([egui::pos2(c.x - 3.2, c.y + 0.2), egui::pos2(c.x - 0.8, c.y + 2.8)], stroke);
                        p.line_segment([egui::pos2(c.x - 0.8, c.y + 2.8), egui::pos2(c.x + 3.6, c.y - 2.6)], stroke);
                    } else {
                        let badge_color = if active {
                            theme::ACCENT_PINK
                        } else {
                            theme::TEXT_MUTED
                        };
                        ui.label(
                            RichText::new(num.to_string())
                                .font(theme::font_semibold(12.0))
                                .color(badge_color),
                        );
                    }
                    ui.add_space(4.0);
                    let label_color = if active {
                        theme::TEXT_PRIMARY
                    } else if completed {
                        theme::TEXT_SECONDARY
                    } else {
                        theme::TEXT_MUTED
                    };
                    ui.label(
                        RichText::new(title)
                            .font(if active {
                                theme::font_semibold(12.5)
                            } else {
                                theme::font_body(12.5)
                            })
                            .color(label_color),
                    );
                });
            });
    });
    ui.add_space(4.0);
}

fn summary_row(ui: &mut egui::Ui, key: &str, val: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("{key}:"))
                .font(theme::font_semibold(12.0))
                .color(theme::TEXT_MUTED),
        );
        ui.label(
            RichText::new(val)
                .font(theme::font_mono(11.5))
                .color(theme::TEXT_PRIMARY),
        );
    });
    ui.add_space(3.0);
}

pub fn run_wizard(args: CliArgs) -> Result<(), String> {
    let title = match args.mode {
        Mode::Uninstall => format!("{APP_DISPLAY_NAME} Uninstaller"),
        _ => format!("{APP_DISPLAY_NAME} Setup v{APP_VERSION}"),
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(&title)
        .with_inner_size([WINDOW_W, WINDOW_H])
        .with_min_inner_size([720.0, 500.0])
        .with_resizable(false)
        .with_maximize_button(false);

    if let Some(icon) = theme::extract_window_icon_from_ico(ICON_ICO_BYTES) {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    eframe::run_native(
        &title,
        options,
        Box::new(move |cc| Ok(Box::new(SetupWizardApp::new(cc, args)))),
    )
    .map_err(|e| format!("Failed to start native Setup UI: {e}"))
}
