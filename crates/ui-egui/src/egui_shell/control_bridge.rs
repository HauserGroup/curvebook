//! Shared `egui`-side GUI-action control bridge used by both offscreen (`inspect_bridge`) and live
//! (`apps/curvebook/src/live_control.rs`) control hosts (`R16.24`).
//!
//! Frame settlement, repaint scheduling, TCP/loopback I/O, and channel wakeup remain strictly in
//! the host (`apps/curvebook`) so `curvebook-ui-egui` stays OS-free and zero-idle-repaint
//! guarantees (`r17_3_idle_repaint`) hold.

use curvebook_doc::ErrorCode;
use curvebook_engine::EngineError;
use curvebook_render::RenderTargetSpec;
use serde_json::{Value, json};

use crate::UiApp;
use crate::egui_shell::{EguiShellViewState, FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, UiIntentOutcome};

pub use super::inspect_bridge::{
    HybridCoexistenceArbiter, LiveInspectSnapshotInput, ParsedInspectParams, ParsedPointerGestureParams, ParsedPressKeyParams,
    ParsedScreenshotParams, ParsedSwitchTabParams, ParsedSwitchTabTarget, ParsedTypeTextParams, build_live_ui_tree_snapshot,
    build_pointer_gesture_batches, build_press_key_batches, build_type_text_batches, clear_right_click_miss_context_menu,
    clear_stale_non_grid_textbox_focus, click_pos_batches, commit_active_grid_inline_edit, ensure_widget_scrolled_into_view_state,
    execute_switch_tab_fallback, find_non_grid_textbox_focus_center, find_switch_tab_widget_in_meta, format_pointer_gesture_result,
    format_press_key_result, format_type_text_result, has_explicit_viewport_override, is_grid_cell_widget_selected_without_inline_edit,
    parse_inspect_params, parse_pointer_gesture_params, parse_press_key_params, parse_screenshot_params, parse_screenshot_params_with_defaults,
    parse_switch_tab_params, parse_type_text_params, prepare_grid_type_text_target, resolve_power_curve_hover_target, resolve_widget_center_in_meta,
    resolve_widget_rect_in_meta, try_switch_power_wizard_stage,
};

/// Fixed envelope headroom reserved by the offscreen `ui.screenshot` control path for the
/// JSON-lines `ControlResponse` wrapper (`{"id":...,"ok":true,"result":...}\n`).
pub const OFFSCREEN_SCREENSHOT_ENVELOPE_HEADROOM_BYTES: usize = 256;

/// Wire-framing and omitted-payload schema contract for [`finalize_screenshot_payload_with_contract`].
///
/// Live (`eframe` `--control-port`) and offscreen (`inspect_bridge`) hosts preserve distinct wire
/// contracts:
/// - [`Self::LiveReplyEnvelope`] measures the exact serialized `ControlResponse` line length and
///   emits `"inline_omitted": true` on path fallback.
/// - [`Self::OffscreenFixedHeadroom`] adds fixed headroom to the payload JSON length and emits
///   `"data_base64_omitted": true` + `"omitted_reason"` on path fallback.
#[derive(Debug, Clone, Copy)]
pub enum ScreenshotWireContract<'a> {
    OffscreenFixedHeadroom { headroom_bytes: usize },
    LiveReplyEnvelope { request_id: &'a Value },
}

/// Compute the exact serialized JSON-lines byte length (including trailing `\n`) of a successful
/// `ControlResponse` envelope carrying `id` and `payload`.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::InternalError`] if serialization fails.
pub fn serialized_control_reply_len(id: &Value, payload: &Value) -> Result<usize, EngineError> {
    let reply = crate::encode_egui_control_response(id.clone(), Ok(payload.clone()));
    let bytes =
        serde_json::to_vec(&reply).map_err(|err| EngineError::with_code(ErrorCode::InternalError, format!("serialize control reply: {err}")))?;
    Ok(bytes.len().saturating_add(1))
}

fn measure_screenshot_frame_len(payload: &Value, contract: ScreenshotWireContract<'_>) -> Result<usize, EngineError> {
    match contract {
        ScreenshotWireContract::OffscreenFixedHeadroom { headroom_bytes } => serde_json::to_string(payload)
            .map(|s| s.len().saturating_add(headroom_bytes))
            .map_err(|e| EngineError::with_code(ErrorCode::InternalError, e.to_string())),
        ScreenshotWireContract::LiveReplyEnvelope { request_id } => serialized_control_reply_len(request_id, payload),
    }
}

/// Encoded PNG screenshot and framing metadata for [`finalize_screenshot_payload_with_contract`].
#[derive(Debug, Clone, Copy)]
pub struct ScreenshotPayloadInput<'a> {
    pub region_raw: &'a str,
    pub target: RenderTargetSpec,
    pub png: &'a [u8],
    pub validated_path: Option<&'a str>,
    pub max_line_bytes: usize,
}

/// Finalize a `ui.screenshot` response payload while enforcing `input.max_line_bytes` (`AUD-13-12`)
/// according to the host's [`ScreenshotWireContract`].
///
/// - When inline `data_base64` fits within `max_line_bytes`: writes `validated_path` (if provided)
///   via `write_file` and returns a single `data_base64` field (never duplicating `png_base64`).
/// - When inline `data_base64` exceeds `max_line_bytes` and `validated_path` is `Some(dest)`:
///   checks that path-only metadata fits within `max_line_bytes` BEFORE calling `write_file`,
///   then writes `dest` and returns path-only metadata using the contract's omission fields.
/// - When inline `data_base64` exceeds `max_line_bytes` and `validated_path` is `None`: fails with
///   [`ErrorCode::ResourceLimit`] and performs zero disk writes.
///
/// # Errors
/// Returns [`EngineError`] on serialization failure, frame-budget overflow, or `write_file` error.
pub fn finalize_screenshot_payload_with_contract<F>(
    input: &ScreenshotPayloadInput<'_>,
    contract: ScreenshotWireContract<'_>,
    write_file: F,
) -> Result<Value, EngineError>
where
    F: FnOnce(&str, &[u8]) -> Result<(), EngineError>,
{
    let ScreenshotPayloadInput { region_raw, target, png, validated_path, max_line_bytes } = *input;
    let RenderTargetSpec { width_px, height_px, dpi } = target;
    let mut base_payload = json!({
        "region": region_raw,
        "width_px": width_px,
        "height_px": height_px,
        "dpi": dpi,
        "format": "png",
        "mime_type": "image/png",
        "bytes_len": png.len(),
        "path": validated_path,
    });

    let b64 = curvebook_platform::base64::encode(png);
    let mut with_inline = base_payload.clone();
    if let Some(map) = with_inline.as_object_mut() {
        map.insert(String::from("data_base64"), Value::String(b64));
    }

    let inline_bytes = measure_screenshot_frame_len(&with_inline, contract)?;
    if inline_bytes <= max_line_bytes {
        if let Some(dest_path) = validated_path {
            write_file(dest_path, png)?;
        }
        return Ok(with_inline);
    }

    let reason =
        format!("screenshot frame ({inline_bytes} bytes) exceeds control line limit ({max_line_bytes} bytes); supply `path` or reduce dimensions");
    if let Some(dest_path) = validated_path {
        if let Some(map) = base_payload.as_object_mut() {
            match contract {
                ScreenshotWireContract::OffscreenFixedHeadroom { .. } => {
                    map.insert(String::from("data_base64_omitted"), Value::Bool(true));
                    map.insert(String::from("omitted_reason"), Value::String(reason));
                }
                ScreenshotWireContract::LiveReplyEnvelope { .. } => {
                    map.insert(String::from("inline_omitted"), Value::Bool(true));
                }
            }
        }
        let meta_bytes = measure_screenshot_frame_len(&base_payload, contract)?;
        if meta_bytes > max_line_bytes {
            return Err(EngineError::with_code(
                ErrorCode::ResourceLimit,
                format!("screenshot response metadata ({meta_bytes} bytes) exceeds control frame limit ({max_line_bytes} bytes)"),
            ));
        }
        write_file(dest_path, png)?;
        Ok(base_payload)
    } else {
        Err(EngineError::with_code(ErrorCode::ResourceLimit, reason))
    }
}

/// Normalize numeric `tab` / `tab_id` parameters to strings and extract the optional zero-based
/// positional tab index for `ui.switch_tab`.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if a numeric index is negative or out of range.
pub fn normalize_indexed_switch_tab_params(params: &Value) -> Result<(Value, Option<usize>), EngineError> {
    let mut cloned = params.clone();
    let mut numeric_index = None;
    if let Some(obj) = cloned.as_object_mut() {
        for key in ["tab", "tab_id"] {
            if let Some(val) = obj.get_mut(key) {
                if let Some(num) = val.as_number() {
                    let Some(idx_u64) = num.as_u64() else {
                        return Err(EngineError::with_code(ErrorCode::BadInput, format!("`{key}` index must be a non-negative integer")));
                    };
                    let idx =
                        usize::try_from(idx_u64).map_err(|_| EngineError::with_code(ErrorCode::BadInput, format!("`{key}` index out of range")))?;
                    *val = Value::String(idx.to_string());
                    if numeric_index.is_none() {
                        numeric_index = Some(idx);
                    }
                } else if let Some(s) = val.as_str()
                    && numeric_index.is_none()
                    && let Ok(idx) = s.trim().parse::<usize>()
                {
                    numeric_index = Some(idx);
                }
            }
        }
    }
    Ok((cloned, numeric_index))
}

/// Look up the `idx`-th tab widget in `meta` across `edit.tab.`, `fit.tab.`, and `result.tab.`
/// prefix groups (in precedence order), falling back to modal-dialog `tab.*`, `*.tab.*`, or
/// `role == "tab"` widgets (`CB-388`) only when none of those primary strips are present.
#[must_use]
pub fn find_indexed_tab_widget_in_meta(meta: &FrameInspectMeta, idx: usize) -> Option<&FrameInspectNodeMeta> {
    for prefix in ["edit.tab.", "fit.tab.", "result.tab."] {
        let matches: Vec<&FrameInspectNodeMeta> = meta.entries.iter().filter(|w| w.widget_id.starts_with(prefix)).collect();
        if !matches.is_empty() {
            return matches.get(idx).copied();
        }
    }
    meta.entries
        .iter()
        .filter(|w| {
            w.z_layer == crate::inspect::ZLayer::ModalDialog && (w.widget_id.starts_with("tab.") || w.widget_id.contains(".tab.") || w.role == "tab")
        })
        .nth(idx)
}

/// Commit `intents` onto `app` once a frame pass has settled, keeping `views` synchronized with
/// `app.egui_views`.
///
/// # Errors
/// Propagates any [`EngineError`] produced while committing the queued UI intents.
pub fn commit_settled_pending_intents(
    app: &mut UiApp,
    views: &mut EguiShellViewState,
    intents: &mut PendingUiIntents,
    will_discard: bool,
) -> Result<Vec<UiIntentOutcome>, EngineError> {
    app.egui_views = views.clone();
    let outcomes = intents.commit_if_settled(app, will_discard)?;
    *views = app.egui_views.clone();
    Ok(outcomes)
}
