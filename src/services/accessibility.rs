use crate::core::prefs::{self, AccessibilityPrefs, ColorblindMode};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use serde_json::{Value, json};

/// IPC namespace router for accessibility operations (also mounted under `settings:*`
/// for `settings:set_accessibility` and `settings:reset_accessibility`).
pub fn handle(op: &str, params: Value, ctx: &AppContext) -> ApiResult<Value> {
    match op {
        "get_accessibility" => handle_get_accessibility(ctx),
        "set_accessibility" => handle_set_accessibility(params, ctx),
        "reset_accessibility" => handle_reset_accessibility(ctx),
        other => Err(ApiError::not_found(format!(
            "Unknown accessibility command: {other}"
        ))),
    }
}

pub fn handle_get_accessibility(ctx: &AppContext) -> ApiResult<Value> {
    let loaded = prefs::load_prefs(&ctx.paths);
    let a11y = loaded.accessibility.normalized();
    Ok(json!({ "accessibility": a11y }))
}

/// Applies full or partial updates to `LauncherPrefs::accessibility`, normalizes & clamps `ui_scale`,
/// and persists atomically via `WritePolicy::internal_state` (safe even while the game is running).
pub fn handle_set_accessibility(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let mut loaded = prefs::load_prefs(&ctx.paths);
    let mut next = loaded.accessibility.normalized();

    // Accept either `{ "accessibility": { ... } }` or flat `{ "ui_scale": 1.25, ... }`
    let patch = params.get("accessibility").unwrap_or(&params);
    if !patch.is_object() {
        return Err(ApiError::validation(
            "Expected JSON object payload for settings:set_accessibility",
        ));
    }

    if let Some(mode_val) = patch.get("colorblind_mode") {
        let mode_str = mode_val.as_str().ok_or_else(|| {
            ApiError::validation("`colorblind_mode` must be a string (none|protanopia|deuteranopia|tritanopia|achromatopsia)")
        })?;
        next.colorblind_mode = ColorblindMode::from_str_opt(mode_str).ok_or_else(|| {
            ApiError::validation(format!("Unknown `colorblind_mode`: `{mode_str}`"))
        })?;
    }
    if let Some(v) = patch.get("semantic_symbols").and_then(|v| v.as_bool()) {
        next.semantic_symbols = v;
    }
    if let Some(v) = patch.get("ui_scale").and_then(|v| v.as_f64()) {
        next.ui_scale = v as f32;
    }
    if let Some(v) = patch.get("high_contrast").and_then(|v| v.as_bool()) {
        next.high_contrast = v;
    }
    if let Some(v) = patch.get("strong_focus_rings").and_then(|v| v.as_bool()) {
        next.strong_focus_rings = v;
    }
    if let Some(v) = patch.get("reduced_motion").and_then(|v| v.as_bool()) {
        next.reduced_motion = v;
    }
    if let Some(v) = patch.get("relaxed_spacing").and_then(|v| v.as_bool()) {
        next.relaxed_spacing = v;
    }

    let normalized = next.normalized();
    loaded.accessibility = normalized.clone();
    prefs::save_prefs(ctx, &loaded)?;

    let payload = json!({ "accessibility": normalized });
    ctx.emitter.emit("accessibility_changed", payload.clone());
    Ok(payload)
}

pub fn handle_reset_accessibility(ctx: &AppContext) -> ApiResult<Value> {
    let mut loaded = prefs::load_prefs(&ctx.paths);
    let defaults = AccessibilityPrefs::default();
    loaded.accessibility = defaults.clone();
    prefs::save_prefs(ctx, &loaded)?;

    let payload = json!({ "accessibility": defaults });
    ctx.emitter.emit("accessibility_changed", payload.clone());
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::dispatch::{AppContext, dispatch};
    use tempfile::TempDir;

    #[test]
    fn ipc_set_and_reset_accessibility_roundtrip_and_clamps() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        std::fs::create_dir_all(&root).unwrap();
        let ctx = AppContext::new_for_test(root);

        let res = dispatch(
            "settings:set_accessibility",
            json!({
                "colorblind_mode": "deuteranopia",
                "semantic_symbols": true,
                "ui_scale": 2.50,
                "high_contrast": true,
                "strong_focus_rings": true,
                "reduced_motion": true,
                "relaxed_spacing": true,
            }),
            &ctx,
        )
        .unwrap();

        let saved: AccessibilityPrefs =
            serde_json::from_value(res["accessibility"].clone()).unwrap();
        assert_eq!(saved.colorblind_mode, ColorblindMode::Deuteranopia);
        assert!(saved.semantic_symbols);
        assert_eq!(saved.ui_scale, crate::core::prefs::UI_SCALE_MAX);
        assert!(saved.high_contrast);
        assert!(saved.strong_focus_rings);
        assert!(saved.reduced_motion);
        assert!(saved.relaxed_spacing);

        // Reload from disk to confirm persistence
        let reloaded = prefs::load_prefs(&ctx.paths);
        assert_eq!(reloaded.accessibility, saved);

        // Partial update preserves other fields
        let partial = dispatch(
            "settings:set_accessibility",
            json!({ "ui_scale": 1.25 }),
            &ctx,
        )
        .unwrap();
        let after_partial: AccessibilityPrefs =
            serde_json::from_value(partial["accessibility"].clone()).unwrap();
        assert_eq!(after_partial.ui_scale, 1.25);
        assert_eq!(after_partial.colorblind_mode, ColorblindMode::Deuteranopia);
        assert!(after_partial.high_contrast);

        // Reset restores defaults cleanly
        let reset = dispatch("settings:reset_accessibility", json!({}), &ctx).unwrap();
        let after_reset: AccessibilityPrefs =
            serde_json::from_value(reset["accessibility"].clone()).unwrap();
        assert!(after_reset.is_default());
    }

    #[test]
    fn ipc_rejects_invalid_colorblind_mode() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        std::fs::create_dir_all(&root).unwrap();
        let ctx = AppContext::new_for_test(root);

        let err = dispatch(
            "settings:set_accessibility",
            json!({ "colorblind_mode": "ultraviolet" }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err.code, crate::ipc::protocol::ErrorCode::Validation);
    }

    #[test]
    fn ipc_accessibility_succeeds_even_when_game_lockfile_is_active() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        let ctx = AppContext::new_for_test(root);
        // Simulate an active running game lock
        ctx.locks.set_test_locked(true, true, false);
        assert!(ctx.locks.is_game_running());

        let res = dispatch(
            "settings:set_accessibility",
            json!({ "high_contrast": true, "reduced_motion": true }),
            &ctx,
        )
        .unwrap();
        assert_eq!(res["accessibility"]["high_contrast"], true);
        assert_eq!(res["accessibility"]["reduced_motion"], true);
    }
}
