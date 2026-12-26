pub mod accessibility_tab;
pub mod controls;
pub mod diagnostics;
pub mod graphics;
pub mod home;
pub mod mods;
pub mod portwatch;
pub mod runners;
pub mod saves;
pub mod settings;

use crate::native_ui::bridge::RpcResponseMsg;
use crate::native_ui::state::SharedAppState;
use serde_json::Value;

/// Uniform view interface implemented by all 6 Wave 3B native views.
/// Allows Wave 3B workers to implement each view completely independently
/// in its own file without ever touching `src/native_ui/mod.rs`.
pub trait LauncherView {
    /// Called when the user navigates onto this view (trigger async RPC refresh here).
    fn on_enter(&mut self, state: &mut SharedAppState);

    /// Called when the user navigates away from this view (release transient caches,
    /// shrink buffers, and stop view-scoped live subscriptions cleanly).
    fn on_leave(&mut self, _state: &mut SharedAppState) {}

    /// Called for every drained RPC response. Return `true` if this view consumed it.
    fn on_rpc_response(&mut self, msg: &RpcResponseMsg, state: &mut SharedAppState) -> bool;

    /// Called for host push events (`game_state_changed`, `log_chunk`, `key_captured`,
    /// `runners_changed`, `setup_progress`, etc.).
    fn on_event(&mut self, _event: &str, _payload: &Value, _state: &mut SharedAppState) {}

    /// Render the view's main workspace UI.
    fn ui(&mut self, ui: &mut egui::Ui, state: &mut SharedAppState);

    /// Called when the user selects "Save All" from the global Unsaved Diff modal.
    fn save_draft(&mut self, _state: &mut SharedAppState) {}

    /// Called when the user selects "Discard All" from the global Unsaved Diff modal.
    fn discard_draft(&mut self, _state: &mut SharedAppState) {}
}
