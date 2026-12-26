use crossbeam_channel::Sender;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    Locked,
    Validation,
    Conflict,
    Io,
    Preflight,
    ExternalGameFiles,
    NotFound,
    Internal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: None,
        }
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn locked(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::Locked, msg)
    }
    pub fn validation(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::Validation, msg)
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::Conflict, msg)
    }
    pub fn io(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::Io, msg)
    }
    pub fn preflight(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::Preflight, msg)
    }
    pub fn external_game_files(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::ExternalGameFiles, msg)
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, msg)
    }
    pub fn internal(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, msg)
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{:?}] {}", self.code, self.message)
    }
}

impl std::error::Error for ApiError {}

impl From<std::io::Error> for ApiError {
    fn from(err: std::io::Error) -> Self {
        Self::io(err.to_string())
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(err: anyhow::Error) -> Self {
        Self::internal(err.to_string())
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

#[derive(Debug, Clone)]
pub enum HostEvent {
    UiEvent { event: String, payload: Value },
    SetCapture { active: bool, mode: Option<String> },
    ForceClose,
    ScreenshotReady,
}

/// Thread-safe event emitter backed by a `crossbeam_channel::Sender<HostEvent>` +
/// `egui::Context::request_repaint()` so the native GPU UI wakes instantaneously
/// on background events while consuming 0.0% idle CPU.
/// Unit tests use `EventEmitter::noop()` without a window/GPU context.
#[derive(Clone, Default)]
pub struct EventEmitter {
    tx: Option<Sender<HostEvent>>,
    egui_ctx: Arc<RwLock<Option<egui::Context>>>,
}

impl EventEmitter {
    pub fn new(tx: Sender<HostEvent>) -> Self {
        Self {
            tx: Some(tx),
            egui_ctx: Arc::new(RwLock::new(None)),
        }
    }

    pub fn noop() -> Self {
        Self {
            tx: None,
            egui_ctx: Arc::new(RwLock::new(None)),
        }
    }

    pub fn attach_egui_ctx(&self, ctx: egui::Context) {
        *self.egui_ctx.write().unwrap() = Some(ctx);
    }

    pub fn request_repaint(&self) {
        if let Some(ctx) = self.egui_ctx.read().unwrap().as_ref() {
            ctx.request_repaint();
        }
    }

    fn send(&self, ev: HostEvent) {
        if let Some(ref tx) = self.tx {
            let _ = tx.send(ev);
            self.request_repaint();
        }
    }

    pub fn emit(&self, event: &str, payload: Value) {
        self.send(HostEvent::UiEvent {
            event: event.to_string(),
            payload,
        });
    }

    pub fn set_capture_mode(&self, active: bool, mode: Option<String>) {
        self.send(HostEvent::SetCapture { active, mode });
    }

    pub fn request_force_close(&self) {
        self.send(HostEvent::ForceClose);
    }

    pub fn signal_screenshot_ready(&self) {
        self.send(HostEvent::ScreenshotReady);
    }
}
