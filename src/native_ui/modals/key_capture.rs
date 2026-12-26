use crate::host::key_capture::{egui_key_to_vk, poll_xinput_buttons};
use crate::native_ui::state::SharedAppState;
use crate::native_ui::theme;
use crate::native_ui::widgets::{self, BadgeTone};
use crate::services::controls::vk_map::{
    self, DRIVING_OVERHAUL_PAD_BUTTONS, KEROSENE_PAD_BUTTONS, KeyDef, VK_WHEEL_DOWN, VK_WHEEL_UP,
    is_hustler_program_key, is_truekeys_synthetic_vk, lookup_by_any_name, lookup_by_vk,
};
use egui::{
    Align2, Area, Color32, CornerRadius, Event, Frame, Id, Key, Margin, Order, PointerButton,
    Pos2, Rect, RichText, Sense, Shadow, Stroke, StrokeKind, Vec2,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    SingleKey,
    Chord,
    VkOnly,
    PadSingle,
    PadCombo,
}

impl CaptureMode {
    pub fn as_ipc_str(self) -> &'static str {
        match self {
            CaptureMode::SingleKey => "single_key",
            CaptureMode::Chord => "chord",
            CaptureMode::VkOnly => "vk_only",
            CaptureMode::PadSingle => "pad_single",
            CaptureMode::PadCombo => "pad_combo",
        }
    }

    pub fn is_pad(self) -> bool {
        matches!(self, CaptureMode::PadSingle | CaptureMode::PadCombo)
    }

    pub fn badge_label(self) -> &'static str {
        match self {
            CaptureMode::SingleKey => "SINGLE KEY / MOUSE",
            CaptureMode::Chord => "MODIFIER CHORD",
            CaptureMode::VkOnly => "WIN32 VK ONLY",
            CaptureMode::PadSingle => "GAMEPAD BUTTON",
            CaptureMode::PadCombo => "GAMEPAD 2-BTN COMBO",
        }
    }

    pub fn instruction(self) -> &'static str {
        match self {
            CaptureMode::SingleKey => {
                "Press any keyboard key, click a mouse button inside this well, or scroll the wheel here."
            }
            CaptureMode::Chord => {
                "Hold Ctrl / Alt / Shift (optional) and press a key — or toggle modifiers below."
            }
            CaptureMode::VkOnly => {
                "Press any keyboard key or click a mouse button inside this well (scroll wheel not supported)."
            }
            CaptureMode::PadSingle => {
                "Press any button on your connected controller, or pick one from the pad grid below."
            }
            CaptureMode::PadCombo => {
                "Hold two buttons simultaneously on your controller (e.g. RB + Left), or pick two below."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyDialect {
    TrueKeys,
    Hustler,
    Kerosene,
    KeroseneChord,
    VkDecimal,
    PadIndex,
    PadCombo,
}

impl KeyDialect {
    pub fn label(self) -> &'static str {
        match self {
            KeyDialect::TrueKeys => "TrueKeys",
            KeyDialect::Hustler => "Hustler",
            KeyDialect::Kerosene => "Kerosene",
            KeyDialect::KeroseneChord => "Kerosene Chord",
            KeyDialect::VkDecimal => "Decimal VK",
            KeyDialect::PadIndex => "Pad Index",
            KeyDialect::PadCombo => "Pad Combo",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CaptureRequest {
    pub title: String,
    pub subtitle: String,
    pub mode: CaptureMode,
    pub dialect: KeyDialect,
    pub current_value: String,
    pub allow_unbind: bool,
    pub allow_auto: bool,
    pub action_id: Option<String>,
    pub bindings_slot: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureOutcome {
    Bound(String),
    Unbound,
    Auto,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct ConflictPreviewItem {
    pub severity: String,
    pub key: String,
    pub context: String,
    pub message: String,
    pub suggestion: Option<String>,
}

#[derive(Debug, Clone)]
struct CapturedPreview {
    formatted_value: String,
    display_label: String,
    vk: Option<u16>,
    truekeys_name: Option<String>,
    hustler_name: Option<String>,
    kerosene_name: Option<String>,
    vk_decimal: Option<u16>,
    source_label: String,
}

/// Pure-native Zero-Global-Hook Key Capture Well Modal (#19, #21.2, #73).
///
/// - NEVER uses `WH_KEYBOARD_LL` / `WH_MOUSE_LL`.
/// - Mouse button & scroll wheel capture is strictly scoped to `well_rect`,
///   keeping `Cancel`, `Unbind`, `Bind Esc`, `Bind Delete`, `Set Auto`, and
///   `Confirm Binding` natively clickable at all times.
/// - Consumes HWND-only `key_captured` events forwarded from `ControlsView::on_event`
///   (for `Mouse4`/`Mouse5`, sided `LShift`/`RShift`/`LCtrl`/`RCtrl`/`LAlt`/`RAlt`,
///   `F10`, `PrintScreen`, `ScrollLock`, `CapsLock`, `Numpad*`) with 90ms dedupe.
/// - Polls XInput (`poll_xinput_buttons`) + `request_repaint_after(33ms)` ONLY while
///   actively open in `PadSingle` or `PadCombo` mode (0.0% idle CPU otherwise).
#[derive(Default)]
pub struct KeyCaptureModal {
    open: bool,
    request: Option<CaptureRequest>,
    captured: Option<CapturedPreview>,
    warning: Option<String>,
    error: Option<String>,
    conflicts: Vec<ConflictPreviewItem>,
    checking_conflicts: bool,
    hw_capture_active: bool,
    last_hw_capture: Option<(u16, Instant)>,
    held_pad_buttons: Vec<String>,
    selected_pad_a: Option<String>,
    selected_pad_b: Option<String>,
    chord_ctrl: bool,
    chord_alt: bool,
    chord_shift: bool,
    screenshot_demo: bool,
}

impl KeyCaptureModal {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self, req: CaptureRequest, state: &SharedAppState) {
        let is_pad = req.mode.is_pad();
        let mode_str = req.mode.as_ipc_str();

        // Pre-seed chord modifier checkboxes if editing an existing chord
        let mut c_ctrl = false;
        let mut c_alt = false;
        let mut c_shift = false;
        if req.mode == CaptureMode::Chord {
            let lower = req.current_value.to_ascii_lowercase();
            c_ctrl = lower.contains("ctrl+");
            c_alt = lower.contains("alt+");
            c_shift = lower.contains("shift+");
        }

        // Pre-seed pad combo pair if editing an existing `A+B` combo
        let mut pad_a = None;
        let mut pad_b = None;
        if req.mode == CaptureMode::PadCombo {
            let parts: Vec<&str> = req
                .current_value
                .split('+')
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            if parts.len() == 2 {
                pad_a = Some(parts[0].to_string());
                pad_b = Some(parts[1].to_string());
            }
        }

        self.open = true;
        self.request = Some(req);
        self.captured = None;
        self.warning = None;
        self.error = None;
        self.conflicts.clear();
        self.checking_conflicts = false;
        self.last_hw_capture = None;
        self.held_pad_buttons.clear();
        self.selected_pad_a = pad_a;
        self.selected_pad_b = pad_b;
        self.chord_ctrl = c_ctrl;
        self.chord_alt = c_alt;
        self.chord_shift = c_shift;
        self.screenshot_demo = false;

        if !is_pad && !state.screenshot_mode {
            self.hw_capture_active = true;
            state.rpc.call(
                "ctrl:start_capture",
                "controls:start_capture",
                json!({ "mode": mode_str }),
            );
        } else {
            self.hw_capture_active = false;
        }
    }

    /// Opens a deterministic preview state for Wave 3C automated modal screenshots
    /// (`state.screenshot_state == Some("key_capture")`), without registering any
    /// OS capture hooks or polling timers.
    pub fn open_screenshot_demo(&mut self) {
        self.open = true;
        self.screenshot_demo = true;
        self.hw_capture_active = false;
        self.request = Some(CaptureRequest {
            title: "Bind: Interact / Pickup / Loot / Carry".to_string(),
            subtitle: "TrueKeys Simple Mode · Paired across [native], [foot], and [vehicle]"
                .to_string(),
            mode: CaptureMode::SingleKey,
            dialect: KeyDialect::TrueKeys,
            current_value: "E".to_string(),
            allow_unbind: true,
            allow_auto: false,
            action_id: Some("interact_loot_carry".to_string()),
            bindings_slot: None,
        });
        let preview = lookup_by_vk(0x47).map(|def| CapturedPreview {
            formatted_value: def.truekeys_name.to_string(),
            display_label: def.display_label.to_string(),
            vk: Some(def.vk),
            truekeys_name: Some(def.truekeys_name.to_string()),
            hustler_name: Some(def.hustler_name.to_string()),
            kerosene_name: def.kerosene_name.map(|s| s.to_string()),
            vk_decimal: def.vk_decimal,
            source_label: "Keyboard".to_string(),
        });
        self.captured = preview;
        self.warning = None;
        self.error = None;
        self.checking_conflicts = false;
        self.conflicts = vec![ConflictPreviewItem {
            severity: "warning".to_string(),
            key: "G".to_string(),
            context: "[foot] / [native]".to_string(),
            message: "G is already assigned to Quick Throw (combat_aim) in [native].".to_string(),
            suggestion: Some("Rebind Quick Throw or pick an unused key such as F or Mouse4.".to_string()),
        }];
    }

    pub fn close(&mut self, state: &SharedAppState) {
        if self.hw_capture_active {
            self.hw_capture_active = false;
            state
                .rpc
                .call("ctrl:stop_capture", "controls:stop_capture", json!({}));
        }
        self.open = false;
        self.request = None;
        self.captured = None;
        self.warning = None;
        self.error = None;
        self.conflicts.clear();
        self.checking_conflicts = false;
        self.held_pad_buttons.clear();
        self.screenshot_demo = false;
    }

    /// Consumes HWND-only `key_captured` push event from `src/host/key_capture.rs`.
    pub fn on_hw_key_event(&mut self, payload: &Value, state: &SharedAppState) {
        if !self.open || self.screenshot_demo {
            return;
        }
        let Some(req) = self.request.clone() else {
            return;
        };
        if req.mode.is_pad() {
            return;
        }
        let Some(vk_u64) = payload.get("vk").and_then(|v| v.as_u64()) else {
            return;
        };
        let vk = vk_u64 as u16;
        let source = match payload
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("wm_input")
        {
            "wm_appcommand" => "Mouse Side Button",
            "wm_syskeydown" => "System Key (HWND)",
            _ => "Raw Keyboard (HWND)",
        };

        self.last_hw_capture = Some((vk, Instant::now()));

        if req.mode == CaptureMode::Chord {
            match vk {
                0xA2 | 0xA3 | 0x11 => {
                    self.chord_ctrl = true;
                    return;
                }
                0xA4 | 0xA5 | 0x12 => {
                    self.chord_alt = true;
                    return;
                }
                0xA0 | 0xA1 | 0x10 => {
                    self.chord_shift = true;
                    return;
                }
                _ => {
                    self.apply_chord_vk(&req, vk, self.chord_ctrl, self.chord_alt, self.chord_shift, source, state);
                    return;
                }
            }
        }

        self.apply_single_vk(&req, vk, source, state);
    }

    /// Consumes the response from `controls:check_conflicts` fired on candidate capture.
    pub fn on_conflict_preview(&mut self, report: &Value) {
        if !self.open {
            return;
        }
        self.checking_conflicts = false;
        self.conflicts.clear();
        if let Some(items) = report.get("items").and_then(|v| v.as_array()) {
            for item in items.iter().take(6) {
                let severity = item
                    .get("severity")
                    .and_then(|v| v.as_str())
                    .unwrap_or("info")
                    .to_string();
                let key = item
                    .get("key")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let context = item
                    .get("context")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let message = item
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let suggestion = item
                    .get("suggestion")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string());
                self.conflicts.push(ConflictPreviewItem {
                    severity,
                    key,
                    context,
                    message,
                    suggestion,
                });
            }
        }
    }

    /// Renders the modal if open. Returns `Some(CaptureOutcome)` on the frame it closes.
    pub fn show(&mut self, ctx: &egui::Context, state: &SharedAppState) -> Option<CaptureOutcome> {
        if !self.open {
            return None;
        }
        let Some(req) = self.request.clone() else {
            self.open = false;
            return None;
        };

        // Gamepad polling ONLY while open in pad mode (0.0% idle CPU when closed or in KBM mode!)
        if req.mode.is_pad() && !self.screenshot_demo {
            let pressed = poll_xinput_buttons();
            self.held_pad_buttons = pressed.iter().map(|s| (*s).to_string()).collect();
            self.handle_xinput_poll(&req, &pressed, state);
            ctx.request_repaint_after(Duration::from_millis(33));
        }

        let screen = ctx.content_rect();
        let mut outcome: Option<CaptureOutcome> = None;
        let mut well_rect = Rect::NOTHING;

        // 1. Full-screen dimmed scrim absorbing background clicks (`Order::Middle`, no fade-in)
        Area::new(Id::unique("key_capture_modal_backdrop"))
            .fixed_pos(screen.min)
            .order(Order::Middle)
            .fade_in(false)
            .interactable(true)
            .show(ctx, |ui| {
                let (r, _resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    r,
                    CornerRadius::ZERO,
                    Color32::from_black_alpha(crate::native_ui::accessibility::modal_scrim_alpha()),
                );
            });

        // 2. Centered Modal Card (`Order::Foreground`, no fade-in, solid opaque Vice-Noir card)
        let modal_w = (screen.width() - 64.0).clamp(480.0, 620.0);
        Area::new(Id::unique("key_capture_modal_card"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(Order::Foreground)
            .fade_in(false)
            .interactable(true)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(theme::bg_surface_1())
                    .stroke(Stroke::new(1.5, theme::border_pink_glow()))
                    .shadow(Shadow {
                        offset: [0, 14],
                        blur: 32,
                        spread: 0,
                        color: Color32::from_black_alpha(185),
                    })
                    .corner_radius(CornerRadius::same(theme::RADIUS_LG))
                    .inner_margin(Margin::same(20))
                    .show(ui, |ui| {
                        ui.set_width(modal_w);
                        ui.set_max_width(modal_w);

                        // Header row (bounded left column so pills never clip on right)
                        let header_left_w = (modal_w - 220.0).max(200.0);
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(header_left_w);
                                ui.set_max_width(header_left_w);
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.label(
                                    RichText::new(&req.title)
                                        .font(theme::font_display(16.5))
                                        .color(theme::text_primary()),
                                );
                                if !req.subtitle.is_empty() {
                                    ui.label(
                                        RichText::new(&req.subtitle)
                                            .font(theme::font_body(12.0))
                                            .color(theme::text_muted()),
                                    );
                                }
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::TOP),
                                |ui| {
                                    widgets::pill_badge(
                                        ui,
                                        req.mode.badge_label(),
                                        BadgeTone::Pink,
                                    );
                                    widgets::pill_badge(
                                        ui,
                                        req.dialect.label(),
                                        BadgeTone::Teal,
                                    );
                                },
                            );
                        });

                        ui.add_space(10.0);

                        // Current binding strip
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Current binding:")
                                    .font(theme::font_body(12.0))
                                    .color(theme::text_muted()),
                            );
                            let cur_lbl = if req.current_value.trim().is_empty() {
                                "Unbound".to_string()
                            } else {
                                req.current_value.clone()
                            };
                            widgets::pill_badge(ui, &cur_lbl, BadgeTone::Neutral);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new("Zero global hooks · Scoped capture well")
                                            .font(theme::font_mono(10.5))
                                            .color(theme::text_muted()),
                                    );
                                },
                            );
                        });

                        ui.add_space(10.0);

                        // === Dedicated Focusable Capture Well ===
                        // Mouse buttons & scroll wheel are ONLY captured inside `well_rect`!
                        let well_border = if self.error.is_some() {
                            theme::accent_crimson()
                        } else if self.captured.is_some() {
                            theme::accent_teal()
                        } else {
                            theme::accent_pink()
                        };
                        let well_bg = if self.error.is_some() {
                            theme::with_alpha(theme::accent_crimson(), 18)
                        } else if self.captured.is_some() {
                            theme::with_alpha(theme::accent_teal(), 16)
                        } else {
                            theme::bg_input()
                        };

                        let well_size = Vec2::new(ui.available_width(), 112.0);
                        let (allocated_rect, well_resp) =
                            ui.allocate_exact_size(well_size, Sense::hover());
                        well_rect = allocated_rect;

                        if well_resp.hovered() && !req.mode.is_pad() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                        }

                        {
                            let p = ui.painter();
                            p.rect_filled(well_rect, CornerRadius::same(12), well_bg);
                            p.rect_stroke(
                                well_rect,
                                CornerRadius::same(12),
                                Stroke::new(1.6, well_border),
                                StrokeKind::Inside,
                            );

                            if let Some(ref cap) = self.captured {
                                // Tactile captured keycap pill centered in well
                                let cap_w = (cap.display_label.len() as f32 * 11.5 + 48.0)
                                    .clamp(120.0, well_rect.width() - 48.0);
                                let cap_rect = Rect::from_center_size(
                                    Pos2::new(well_rect.center().x, well_rect.center().y - 14.0),
                                    Vec2::new(cap_w, 42.0),
                                );
                                p.rect_filled(cap_rect, CornerRadius::same(8), theme::bg_surface_3());
                                p.rect_stroke(
                                    cap_rect,
                                    CornerRadius::same(8),
                                    Stroke::new(1.5, theme::accent_teal()),
                                    StrokeKind::Inside,
                                );
                                p.text(
                                    cap_rect.center(),
                                    Align2::CENTER_CENTER,
                                    &cap.display_label,
                                    theme::font_mono(18.0),
                                    theme::text_primary(),
                                );
                                p.text(
                                    Pos2::new(well_rect.center().x, well_rect.center().y + 24.0),
                                    Align2::CENTER_CENTER,
                                    format!(
                                        "Captured via {} · Press another input to replace, or click Confirm",
                                        cap.source_label
                                    ),
                                    theme::font_body(11.5),
                                    theme::text_secondary(),
                                );
                            } else {
                                let waiting_title = if req.mode.is_pad() {
                                    if self.held_pad_buttons.is_empty() {
                                        "LISTENING FOR GAMEPAD INPUT..."
                                    } else {
                                        "BUTTON DETECTED"
                                    }
                                } else {
                                    "PRESS ANY KEY OR CLICK INSIDE THIS WELL"
                                };
                                p.text(
                                    Pos2::new(well_rect.center().x, well_rect.center().y - 12.0),
                                    Align2::CENTER_CENTER,
                                    waiting_title,
                                    theme::font_display(14.5),
                                    well_border,
                                );
                                p.text(
                                    Pos2::new(well_rect.center().x, well_rect.center().y + 14.0),
                                    Align2::CENTER_CENTER,
                                    req.mode.instruction(),
                                    theme::font_body(11.5),
                                    theme::text_secondary(),
                                );
                            }
                        }

                        // Chord modifier toggles (Chord mode)
                        if req.mode == CaptureMode::Chord {
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Chord Modifiers:")
                                        .font(theme::font_semibold(12.0))
                                        .color(theme::text_secondary()),
                                );
                                let mut mod_changed = false;
                                if ui.checkbox(&mut self.chord_ctrl, "Ctrl").changed() {
                                    mod_changed = true;
                                }
                                if ui.checkbox(&mut self.chord_alt, "Alt").changed() {
                                    mod_changed = true;
                                }
                                if ui.checkbox(&mut self.chord_shift, "Shift").changed() {
                                    mod_changed = true;
                                }
                                if mod_changed {
                                    if let Some(vk) = self.captured.as_ref().and_then(|c| c.vk) {
                                        self.apply_chord_vk(
                                            &req,
                                            vk,
                                            self.chord_ctrl,
                                            self.chord_alt,
                                            self.chord_shift,
                                            "Chord Modifiers",
                                            state,
                                        );
                                    }
                                }
                            });
                        }

                        // Gamepad clickable selector grid fallback (PadSingle / PadCombo)
                        if req.mode == CaptureMode::PadSingle {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("Or select a DrivingOverhaul pad button:")
                                    .font(theme::font_semibold(11.5))
                                    .color(theme::text_muted()),
                            );
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for &(idx, label) in DRIVING_OVERHAUL_PAD_BUTTONS {
                                    let active = self
                                        .captured
                                        .as_ref()
                                        .is_some_and(|c| c.formatted_value == idx.to_string());
                                    let hi = if active { Some(theme::accent_teal()) } else { None };
                                    if widgets::keycap_chip(ui, label, hi).clicked() {
                                        self.apply_pad_single(&req, idx, label, "Pad Grid", state);
                                    }
                                }
                            });
                        } else if req.mode == CaptureMode::PadCombo {
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Or click 2 buttons to build a combo:")
                                        .font(theme::font_semibold(11.5))
                                        .color(theme::text_muted()),
                                );
                                if !self.held_pad_buttons.is_empty() {
                                    let held_txt =
                                        format!("Held: {}", self.held_pad_buttons.join(" + "));
                                    widgets::pill_badge(ui, &held_txt, BadgeTone::Teal);
                                }
                            });
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for &btn in KEROSENE_PAD_BUTTONS {
                                    let is_a = self.selected_pad_a.as_deref() == Some(btn);
                                    let is_b = self.selected_pad_b.as_deref() == Some(btn);
                                    let hi = if is_a {
                                        Some(theme::accent_pink())
                                    } else if is_b {
                                        Some(theme::accent_teal())
                                    } else {
                                        None
                                    };
                                    if widgets::keycap_chip(ui, btn, hi).clicked() {
                                        if is_a {
                                            self.selected_pad_a = self.selected_pad_b.take();
                                        } else if is_b {
                                            self.selected_pad_b = None;
                                        } else if self.selected_pad_a.is_none() {
                                            self.selected_pad_a = Some(btn.to_string());
                                        } else if self.selected_pad_b.is_none() {
                                            self.selected_pad_b = Some(btn.to_string());
                                        } else {
                                            self.selected_pad_a = self.selected_pad_b.take();
                                            self.selected_pad_b = Some(btn.to_string());
                                        }
                                        if let (Some(a), Some(b)) = (
                                            self.selected_pad_a.clone(),
                                            self.selected_pad_b.clone(),
                                        ) {
                                            self.apply_pad_combo(&req, &a, &b, "Pad Grid", state);
                                        }
                                    }
                                }
                            });
                        }

                        // 4-Dialect Keycap Preview Strip (for keyboard/mouse captures)
                        if let Some(ref cap) = self.captured {
                            if !req.mode.is_pad() {
                                ui.add_space(10.0);
                                Frame::new()
                                    .fill(theme::bg_surface_2())
                                    .stroke(Stroke::new(1.0, theme::border_subtle()))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.columns(4, |cols| {
                                            render_dialect_cell(
                                                &mut cols[0],
                                                "TrueKeys",
                                                cap.truekeys_name.as_deref().unwrap_or("--"),
                                                req.dialect == KeyDialect::TrueKeys,
                                            );
                                            render_dialect_cell(
                                                &mut cols[1],
                                                "Hustler",
                                                cap.hustler_name.as_deref().unwrap_or("--"),
                                                req.dialect == KeyDialect::Hustler,
                                            );
                                            render_dialect_cell(
                                                &mut cols[2],
                                                "Kerosene",
                                                cap.kerosene_name.as_deref().unwrap_or("N/A"),
                                                matches!(
                                                    req.dialect,
                                                    KeyDialect::Kerosene
                                                        | KeyDialect::KeroseneChord
                                                ),
                                            );
                                            let vk_str = match (cap.vk_decimal, cap.vk) {
                                                (Some(d), Some(v)) => format!("{d} (0x{v:02X})"),
                                                (Some(d), None) => format!("{d}"),
                                                _ => "None".to_string(),
                                            };
                                            render_dialect_cell(
                                                &mut cols[3],
                                                "Win32 VK",
                                                &vk_str,
                                                req.dialect == KeyDialect::VkDecimal,
                                            );
                                        });
                                    });
                            }
                        }

                        // Error / Warning Banners
                        if let Some(ref err) = self.error {
                            ui.add_space(8.0);
                            widgets::callout_banner(ui, BadgeTone::Crimson, "Blocked Key", err, None);
                        }
                        if let Some(ref warn) = self.warning {
                            ui.add_space(8.0);
                            widgets::callout_banner(ui, BadgeTone::Gold, "Heads Up", warn, None);
                        }

                        // Live Conflict Preview
                        if self.checking_conflicts {
                            ui.add_space(8.0);
                            widgets::loading_spinner_row(ui, "Checking conflicts across all active configs...");
                        } else if !self.conflicts.is_empty() {
                            ui.add_space(8.0);
                            Frame::new()
                                .fill(theme::bg_surface_2())
                                .stroke(Stroke::new(1.0, theme::border_subtle()))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.label(
                                        RichText::new(format!(
                                            "Live Conflict Preview ({})",
                                            self.conflicts.len()
                                        ))
                                        .font(theme::font_semibold(11.5))
                                        .color(theme::text_secondary()),
                                    );
                                    ui.add_space(4.0);
                                    for item in &self.conflicts {
                                        let tone = match item.severity.as_str() {
                                            "error" => BadgeTone::Crimson,
                                            "warning" => BadgeTone::Gold,
                                            _ => BadgeTone::Muted,
                                        };
                                        ui.horizontal_wrapped(|ui| {
                                            widgets::pill_badge(
                                                ui,
                                                &item.severity.to_ascii_uppercase(),
                                                tone,
                                            );
                                            ui.label(
                                                RichText::new(&item.message)
                                                    .font(theme::font_body(11.5))
                                                    .color(theme::text_primary()),
                                            );
                                        });
                                    }
                                });
                        } else if self.captured.is_some() && self.error.is_none() {
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                widgets::pill_badge(ui, "NO CONFLICTS", BadgeTone::Mint);
                                ui.label(
                                    RichText::new(
                                        "No reserved engine or same-section collisions detected.",
                                    )
                                    .font(theme::font_body(11.5))
                                    .color(theme::text_muted()),
                                );
                            });
                        }

                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(8.0);

                        // === Explicit Action Bar (STRICTLY OUTSIDE `well_rect`) ===
                        // Quick-bind buttons on left so Esc / Delete remain bindable even though
                        // pressing Esc cancels and pressing Delete unbinds!
                        ui.horizontal_wrapped(|ui| {
                            if !req.mode.is_pad() {
                                let esc_allowed = req.dialect != KeyDialect::Kerosene;
                                if ui
                                    .add_enabled(
                                        esc_allowed,
                                        egui::Button::new(
                                            RichText::new("Bind Esc")
                                                .font(theme::font_semibold(11.5))
                                                .color(if esc_allowed {
                                                    theme::text_secondary()
                                                } else {
                                                    theme::text_muted()
                                                }),
                                        )
                                        .fill(theme::bg_surface_2())
                                        .stroke(Stroke::new(1.0, theme::border_subtle()))
                                        .corner_radius(CornerRadius::same(7)),
                                    )
                                    .on_hover_text(if esc_allowed {
                                        "Explicitly bind Escape (pressing Esc on keyboard cancels this dialog)"
                                    } else {
                                        "Kerosene standalone hotkeys do not accept Escape"
                                    })
                                    .clicked()
                                {
                                    if req.mode == CaptureMode::Chord {
                                        self.apply_chord_vk(
                                            &req,
                                            0x1B,
                                            self.chord_ctrl,
                                            self.chord_alt,
                                            self.chord_shift,
                                            "Manual Button",
                                            state,
                                        );
                                    } else {
                                        self.apply_single_vk(&req, 0x1B, "Manual Button", state);
                                    }
                                }

                                if widgets::secondary_button(ui, "Bind Delete")
                                    .on_hover_text(
                                        "Explicitly bind Delete (pressing Delete on keyboard unbinds)",
                                    )
                                    .clicked()
                                {
                                    if req.mode == CaptureMode::Chord {
                                        self.apply_chord_vk(
                                            &req,
                                            0x2E,
                                            self.chord_ctrl,
                                            self.chord_alt,
                                            self.chord_shift,
                                            "Manual Button",
                                            state,
                                        );
                                    } else {
                                        self.apply_single_vk(&req, 0x2E, "Manual Button", state);
                                    }
                                }
                            }

                            if req.allow_auto
                                && widgets::accent_button(ui, "Set Auto", BadgeTone::Teal).clicked()
                            {
                                outcome = Some(CaptureOutcome::Auto);
                            }

                            if req.allow_unbind
                                && widgets::danger_button(ui, "Unbind").clicked()
                            {
                                outcome = Some(CaptureOutcome::Unbound);
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let can_confirm =
                                        self.captured.is_some() && self.error.is_none();
                                    if widgets::gradient_cta_button(
                                        ui,
                                        "Confirm Binding",
                                        None,
                                        Vec2::new(146.0, 32.0),
                                        can_confirm,
                                    )
                                    .clicked()
                                    {
                                        if let Some(ref cap) = self.captured {
                                            outcome = Some(CaptureOutcome::Bound(
                                                cap.formatted_value.clone(),
                                            ));
                                        }
                                    }

                                    if widgets::secondary_button(ui, "Cancel").clicked() {
                                        outcome = Some(CaptureOutcome::Cancelled);
                                    }
                                },
                            );
                        });
                    });
            });

        // 3. Process keyboard / well-scoped mouse / well-scoped wheel input
        //    (skipped if a button above already produced an outcome or in screenshot demo)
        if outcome.is_none() && !self.screenshot_demo {
            let (events, pointer_pos, scroll_y) = ctx.input(|i| {
                (
                    i.events.clone(),
                    i.pointer.latest_pos(),
                    i.smooth_scroll_delta.y,
                )
            });

            // Keyboard events (Esc cancels, Delete unbinds, other keys capture in non-pad modes)
            for ev in &events {
                if let Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } = *ev
                {
                    if key == Key::Escape && !modifiers.any() {
                        outcome = Some(CaptureOutcome::Cancelled);
                        break;
                    }
                    if key == Key::Delete && !modifiers.any() && req.allow_unbind {
                        outcome = Some(CaptureOutcome::Unbound);
                        break;
                    }
                    if !req.mode.is_pad() {
                        if let Some(vk) = egui_key_to_vk(key) {
                            // 90ms dedupe so HWND WM_INPUT (LShift/RShift/Numpad*/F10/PrintScreen)
                            // is never clobbered by generic egui key events!
                            let skip_dedupe = self.last_hw_capture.is_some_and(|(hw_vk, at)| {
                                at.elapsed() < Duration::from_millis(90)
                                    && (hw_vk == vk
                                        || (0x60..=0x6F).contains(&hw_vk)
                                        || matches!(
                                            hw_vk,
                                            0xA0 | 0xA1 | 0xA2 | 0xA3 | 0xA4 | 0xA5
                                        ))
                            });
                            if !skip_dedupe {
                                if req.mode == CaptureMode::Chord {
                                    let ctrl = modifiers.ctrl || self.chord_ctrl;
                                    let alt = modifiers.alt || self.chord_alt;
                                    let shift = modifiers.shift || self.chord_shift;
                                    self.chord_ctrl = ctrl;
                                    self.chord_alt = alt;
                                    self.chord_shift = shift;
                                    self.apply_chord_vk(
                                        &req,
                                        vk,
                                        ctrl,
                                        alt,
                                        shift,
                                        "Keyboard",
                                        state,
                                    );
                                } else {
                                    self.apply_single_vk(&req, vk, "Keyboard", state);
                                }
                            }
                        }
                    }
                }
            }

            // Mouse buttons STRICTLY scoped to `well_rect` (never hijacks modal buttons!)
            if outcome.is_none() && !req.mode.is_pad() {
                for ev in &events {
                    if let Event::PointerButton {
                        pos,
                        button,
                        pressed: true,
                        ..
                    } = *ev
                    {
                        if well_rect.contains(pos) {
                            let vk = match button {
                                PointerButton::Primary => 0x01,
                                PointerButton::Secondary => 0x02,
                                PointerButton::Middle => 0x04,
                                PointerButton::Extra1 => 0x05,
                                PointerButton::Extra2 => 0x06,
                            };
                            if req.mode == CaptureMode::Chord {
                                self.error = Some(
                                    "Kerosene macro chords only support keyboard keys (not mouse buttons)."
                                        .to_string(),
                                );
                            } else {
                                self.apply_single_vk(&req, vk, "Mouse Well", state);
                            }
                        }
                    }
                }

                // Scroll wheel STRICTLY scoped to `well_rect`
                if scroll_y.abs() > 0.1
                    && pointer_pos.is_some_and(|p| well_rect.contains(p))
                {
                    let vk = if scroll_y > 0.0 {
                        VK_WHEEL_UP
                    } else {
                        VK_WHEEL_DOWN
                    };
                    if matches!(req.mode, CaptureMode::VkOnly | CaptureMode::Chord) {
                        self.error = Some(
                            "Mouse scroll wheel has no Win32 Virtual-Key code and cannot be bound here."
                                .to_string(),
                        );
                    } else {
                        self.apply_single_vk(&req, vk, "Mouse Wheel", state);
                    }
                }
            }
        }

        if outcome.is_some() {
            self.close(state);
        }
        outcome
    }

    fn apply_single_vk(
        &mut self,
        req: &CaptureRequest,
        vk: u16,
        source: &str,
        state: &SharedAppState,
    ) {
        if self.error.is_none()
            && self.captured.as_ref().and_then(|c| c.vk) == Some(vk)
        {
            return;
        }
        self.error = None;
        self.warning = None;

        if is_truekeys_synthetic_vk(vk) {
            self.error = Some(
                "F13-F23 are reserved internal TrueKeys synthetic plumbing keys and cannot be bound directly."
                    .to_string(),
            );
            return;
        }
        if req.dialect == KeyDialect::Hustler && is_hustler_program_key(vk) {
            self.error = Some(
                "F5-F10 are reserved Hustler program hotkeys and cannot be bound in bindings.ini."
                    .to_string(),
            );
            return;
        }

        let Some(def) = lookup_by_vk(vk) else {
            self.error = Some(format!(
                "Virtual-Key 0x{vk:02X} ({vk}) is not in the supported launcher key table."
            ));
            return;
        };

        if req.mode == CaptureMode::VkOnly && (!def.is_real_vk || def.vk_decimal.is_none()) {
            self.error = Some(format!(
                "{} is not a real Win32 Virtual-Key and cannot be written to this mod's INI.",
                def.display_label
            ));
            return;
        }

        let formatted = match req.dialect {
            KeyDialect::TrueKeys => def.truekeys_name.to_string(),
            KeyDialect::Hustler => def.hustler_name.to_string(),
            KeyDialect::Kerosene => match def.kerosene_name {
                Some(kn) => kn.to_string(),
                None => {
                    self.error = Some(format!(
                        "`{}` is excluded by Kerosene standalone hotkeys (W/A/S/D, bare modifiers, mouse, and Esc are not accepted).",
                        def.display_label
                    ));
                    return;
                }
            },
            KeyDialect::VkDecimal => match def.vk_decimal {
                Some(dec) => dec.to_string(),
                None => {
                    self.error = Some(format!(
                        "`{}` has no decimal Win32 VK code.",
                        def.display_label
                    ));
                    return;
                }
            },
            KeyDialect::KeroseneChord => def
                .kerosene_name
                .unwrap_or(def.truekeys_name)
                .to_string(),
            KeyDialect::PadIndex | KeyDialect::PadCombo => return,
        };

        self.set_captured_from_def(req, def, formatted, def.display_label.to_string(), source, state);
    }

    fn apply_chord_vk(
        &mut self,
        req: &CaptureRequest,
        vk: u16,
        ctrl: bool,
        alt: bool,
        shift: bool,
        source: &str,
        state: &SharedAppState,
    ) {
        self.error = None;
        self.warning = None;

        if is_truekeys_synthetic_vk(vk) {
            self.error = Some("F13-F23 cannot be bound in a chord.".to_string());
            return;
        }
        let Some(def) = lookup_by_vk(vk) else {
            self.error = Some(format!("Unsupported key VK 0x{vk:02X}."));
            return;
        };
        if def.is_modifier || !def.is_real_vk || matches!(vk, 0x01..=0x06) {
            self.error = Some(
                "Choose a non-modifier keyboard key as the main key of the chord.".to_string(),
            );
            return;
        }

        let mut raw = String::new();
        if ctrl {
            raw.push_str("Ctrl+");
        }
        if alt {
            raw.push_str("Alt+");
        }
        if shift {
            raw.push_str("Shift+");
        }
        raw.push_str(def.kerosene_name.unwrap_or(def.truekeys_name));

        match vk_map::canonicalize_kerosene_chord(&raw) {
            Ok(canon) => {
                self.set_captured_from_def(req, def, canon.clone(), canon, source, state);
            }
            Err(msg) => {
                self.error = Some(msg);
            }
        }
    }

    fn set_captured_from_def(
        &mut self,
        req: &CaptureRequest,
        def: &'static KeyDef,
        formatted_value: String,
        display_label: String,
        source: &str,
        state: &SharedAppState,
    ) {
        self.captured = Some(CapturedPreview {
            formatted_value: formatted_value.clone(),
            display_label,
            vk: Some(def.vk),
            truekeys_name: Some(def.truekeys_name.to_string()),
            hustler_name: Some(def.hustler_name.to_string()),
            kerosene_name: def.kerosene_name.map(|s| s.to_string()),
            vk_decimal: def.vk_decimal,
            source_label: source.to_string(),
        });
        self.trigger_conflict_check(req, &formatted_value, state);
    }

    fn handle_xinput_poll(
        &mut self,
        req: &CaptureRequest,
        pressed: &[&'static str],
        state: &SharedAppState,
    ) {
        if pressed.is_empty() {
            return;
        }
        match req.mode {
            CaptureMode::PadSingle => {
                let first = pressed[0];
                if let Some((idx, label)) = xinput_to_driving_pad(first) {
                    let already = self
                        .captured
                        .as_ref()
                        .is_some_and(|c| c.formatted_value == idx.to_string());
                    if !already {
                        self.apply_pad_single(req, idx, label, "XInput Controller", state);
                    }
                }
            }
            CaptureMode::PadCombo => {
                if pressed.len() >= 2 {
                    let a = xinput_to_kerosene_pad(pressed[0]);
                    let b = xinput_to_kerosene_pad(pressed[1]);
                    if a != b {
                        let combo = format!("{a}+{b}");
                        let already = self
                            .captured
                            .as_ref()
                            .is_some_and(|c| c.formatted_value.eq_ignore_ascii_case(&combo));
                        if !already {
                            self.selected_pad_a = Some(a.to_string());
                            self.selected_pad_b = Some(b.to_string());
                            self.apply_pad_combo(req, a, b, "XInput Controller", state);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn apply_pad_single(
        &mut self,
        req: &CaptureRequest,
        idx: u8,
        label: &str,
        source: &str,
        state: &SharedAppState,
    ) {
        self.error = None;
        self.warning = None;
        let formatted = idx.to_string();
        self.captured = Some(CapturedPreview {
            formatted_value: formatted.clone(),
            display_label: format!("{label} ({idx})"),
            vk: None,
            truekeys_name: None,
            hustler_name: None,
            kerosene_name: None,
            vk_decimal: None,
            source_label: source.to_string(),
        });
        self.trigger_conflict_check(req, &formatted, state);
    }

    fn apply_pad_combo(
        &mut self,
        req: &CaptureRequest,
        a: &str,
        b: &str,
        source: &str,
        state: &SharedAppState,
    ) {
        self.error = None;
        self.warning = None;
        let raw = format!("{a}+{b}");
        match vk_map::canonicalize_kerosene_pad_combo(&raw, req.allow_auto) {
            Ok(canon) => {
                if canon.eq_ignore_ascii_case("RB+Right") || canon.eq_ignore_ascii_case("Right+RB") {
                    self.warning = Some(
                        "RB+Right is Kerosene's default menu open shortcut — ensure this does not clash with your menu_pad."
                            .to_string(),
                    );
                }
                self.captured = Some(CapturedPreview {
                    formatted_value: canon.clone(),
                    display_label: canon.clone(),
                    vk: None,
                    truekeys_name: None,
                    hustler_name: None,
                    kerosene_name: Some(canon.clone()),
                    vk_decimal: None,
                    source_label: source.to_string(),
                });
                self.trigger_conflict_check(req, &canon, state);
            }
            Err(e) => {
                self.error = Some(e);
            }
        }
    }

    fn trigger_conflict_check(&mut self, req: &CaptureRequest, key: &str, state: &SharedAppState) {
        if self.screenshot_demo || req.mode.is_pad() {
            return;
        }
        // Convert decimal VK into canonical key name for backend conflict lookup
        let lookup_key = if req.dialect == KeyDialect::VkDecimal {
            lookup_by_any_name(key)
                .map(|d| d.truekeys_name.to_string())
                .unwrap_or_else(|| key.to_string())
        } else {
            key.to_string()
        };

        let mut proposed = serde_json::Map::new();
        proposed.insert("key".to_string(), Value::String(lookup_key));
        if let Some(ref aid) = req.action_id {
            proposed.insert("action_id".to_string(), Value::String(aid.clone()));
        }
        if let Some(ref slot) = req.bindings_slot {
            proposed.insert("bindings_slot".to_string(), Value::String(slot.clone()));
        }

        self.checking_conflicts = true;
        self.conflicts.clear();
        state.rpc.call(
            "ctrl:check_conflicts",
            "controls:check_conflicts",
            json!({ "proposed": Value::Object(proposed) }),
        );
    }
}

fn render_dialect_cell(ui: &mut egui::Ui, label: &str, value: &str, active: bool) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(
            RichText::new(label)
                .font(theme::font_semibold(10.0))
                .color(if active {
                    theme::accent_pink()
                } else {
                    theme::text_muted()
                }),
        );
        ui.label(
            RichText::new(value)
                .font(theme::font_mono(12.0))
                .color(if active {
                    theme::text_primary()
                } else {
                    theme::text_secondary()
                }),
        );
    });
}

fn xinput_to_driving_pad(btn: &str) -> Option<(u8, &'static str)> {
    match btn {
        "A" => Some((1, "Pad A")),
        "B" => Some((2, "Pad B")),
        "X" => Some((3, "Pad X")),
        "Y" => Some((4, "Pad Y")),
        "LB" => Some((5, "Pad LB")),
        "RB" => Some((6, "Pad RB")),
        "Up" => Some((7, "Pad Up")),
        "Down" => Some((8, "Pad Down")),
        "Left" => Some((9, "Pad Left")),
        "Right" => Some((10, "Pad Right")),
        _ => None,
    }
}

fn xinput_to_kerosene_pad(btn: &str) -> &'static str {
    match btn {
        "Start" => "Menu",
        "Back" => "View",
        "A" => "A",
        "B" => "B",
        "X" => "X",
        "Y" => "Y",
        "LB" => "LB",
        "RB" => "RB",
        "LT" => "LT",
        "RT" => "RT",
        "LS" => "LS",
        "RS" => "RS",
        "Up" => "Up",
        "Down" => "Down",
        "Left" => "Left",
        "Right" => "Right",
        _ => "A",
    }
}
