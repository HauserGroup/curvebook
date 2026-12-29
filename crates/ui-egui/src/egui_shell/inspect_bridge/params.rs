//! Parameter parsing and strict key/applicability validation for the 7 GUI control actions
//! (`ui.inspect`, `ui.screenshot`, `ui.invoke_menu`, `ui.pointer_gesture`, `ui.type_text`,
//! `ui.press_key`, `ui.switch_tab`).

use curvebook_doc::ErrorCode;
use curvebook_engine::EngineError;
use curvebook_math::SafeClamp;
use egui::{Key, Modifiers};
use serde_json::Value;

use super::input::{parse_egui_key, to_egui_modifiers};
use crate::control_io::{
    bad_input_pointer_err, first_non_null_key, has_non_null_key, opt_bool_param, opt_finite_f64_param, opt_non_empty_str_param, opt_str_param,
    parse_bounded_u32, reject_unknown_keys, reject_unknown_keys_in_object, require_params_object_or_null,
};
use crate::inspect::ScreenshotRegionTarget;
use crate::interaction::{KeyModifiers, ViewportMetrics};

/// Canonical scopes accepted by `ui.inspect` (matches `crates/mcp/src/gui_tools.rs`).
pub const VALID_INSPECT_SCOPES: &[&str] = &["all", "workspace", "dialog", "grid", "navigator", "canvas", "menus", "toolbar", "tabs"];

const VIEWPORT_OBJECT_KEYS: &[&str] =
    &["logical_width", "width", "width_pt", "width_px", "logical_height", "height", "height_pt", "height_px", "scale_factor", "scale", "dpi"];
const MODIFIER_KEYS: &[&str] = &["shift", "ctrl", "alt", "meta", "cmd", "command"];

const INSPECT_ALLOWED_KEYS: &[&str] = &[
    "scope",
    "include_bounds",
    "viewport",
    "metrics",
    "logical_width",
    "width",
    "width_pt",
    "width_px",
    "logical_height",
    "height",
    "height_pt",
    "height_px",
    "scale_factor",
    "scale",
    "dpi",
];

const SCREENSHOT_ALLOWED_KEYS: &[&str] = &["region", "target", "width_px", "height_px", "dpi", "scale_factor", "path"];

const INVOKE_MENU_ALLOWED_KEYS: &[&str] = &["command_id", "command", "path", "menu_path", "params"];

const POINTER_GESTURE_ALLOWED_KEYS: &[&str] = &[
    "kind",
    "action",
    "gesture",
    "button",
    "modifiers",
    "shift",
    "ctrl",
    "alt",
    "meta",
    "cmd",
    "command",
    "viewport",
    "metrics",
    "logical_width",
    "width",
    "width_pt",
    "width_px",
    "logical_height",
    "height",
    "height_pt",
    "height_px",
    "scale_factor",
    "scale",
    "dpi",
    "widget_id",
    "target_id",
    "to_widget_id",
    "end_widget_id",
    "x",
    "y",
    "to_x",
    "end_x",
    "to_y",
    "end_y",
    "delta_x",
    "delta_y",
    "scale_delta",
    "hover_fraction_x",
    "fraction_x",
    "hover_n",
];

const TYPE_TEXT_ALLOWED_KEYS: &[&str] = &[
    "text",
    "clear_first",
    "clear_existing",
    "replace",
    "submit",
    "commit_enter",
    "press_enter",
    "widget_id",
    "target_widget_id",
    "viewport",
    "metrics",
    "logical_width",
    "width",
    "width_pt",
    "width_px",
    "logical_height",
    "height",
    "height_pt",
    "height_px",
    "scale_factor",
    "scale",
    "dpi",
];

const PRESS_KEY_ALLOWED_KEYS: &[&str] = &[
    "key",
    "modifiers",
    "shift",
    "ctrl",
    "alt",
    "meta",
    "cmd",
    "command",
    "repeat",
    "viewport",
    "metrics",
    "logical_width",
    "width",
    "width_pt",
    "width_px",
    "logical_height",
    "height",
    "height_pt",
    "height_px",
    "scale_factor",
    "scale",
    "dpi",
];

const SWITCH_TAB_ALLOWED_KEYS: &[&str] = &[
    "sheet_id",
    "tab_id",
    "tab",
    "tab_index",
    "widget_id",
    "id",
    "viewport",
    "metrics",
    "logical_width",
    "width",
    "width_pt",
    "width_px",
    "logical_height",
    "height",
    "height_pt",
    "height_px",
    "scale_factor",
    "scale",
    "dpi",
];

const NUMERIC_TAB_INDICES: [&str; 64] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20", "21", "22", "23", "24", "25",
    "26", "27", "28", "29", "30", "31", "32", "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47", "48", "49",
    "50", "51", "52", "53", "54", "55", "56", "57", "58", "59", "60", "61", "62", "63",
];

pub(super) fn bad_input_err(msg: impl Into<String>) -> EngineError {
    EngineError::with_code(ErrorCode::BadInput, msg)
}

fn reject_duplicate_aliases(params: &Value, prefix: &str, keys: &[&str], method: &str) -> Result<(), EngineError> {
    let mut first: Option<&str> = None;
    for &key in keys {
        if has_non_null_key(params, key) {
            if let Some(prev) = first {
                return Err(bad_input_pointer_err(format!("{prefix}/{key}"), format!("`{method}` cannot specify both `{prev}` and `{key}`")));
            }
            first = Some(key);
        }
    }
    Ok(())
}

fn parse_pointer_button_str(button: &str) -> Result<egui::PointerButton, EngineError> {
    match button.trim().to_ascii_lowercase().as_str() {
        "primary" | "left" => Ok(egui::PointerButton::Primary),
        "secondary" | "right" => Ok(egui::PointerButton::Secondary),
        "middle" => Ok(egui::PointerButton::Middle),
        other => Err(bad_input_pointer_err("/button", format!("unsupported pointer button `{other}`"))),
    }
}

fn parse_viewport_metrics_from_params(params: &Value, method: &str) -> Result<ViewportMetrics, EngineError> {
    let has_viewport = has_non_null_key(params, "viewport");
    let has_metrics = has_non_null_key(params, "metrics");
    if has_viewport && has_metrics {
        return Err(bad_input_pointer_err("/metrics", format!("`{method}` cannot specify both `viewport` and `metrics`")));
    }

    let (vp_obj, ptr_prefix) = if let Some(nest_key) = if has_viewport {
        Some("viewport")
    } else if has_metrics {
        Some("metrics")
    } else {
        None
    } {
        let nested = params.get(nest_key).unwrap_or(&Value::Null);
        let Some(map) = nested.as_object() else {
            return Err(bad_input_pointer_err(format!("/{nest_key}"), format!("`{nest_key}` must be a JSON object")));
        };
        let prefix = format!("/{nest_key}");
        reject_unknown_keys_in_object(map, method, &prefix, VIEWPORT_OBJECT_KEYS)?;
        if let Some(flat_key) = first_non_null_key(params, VIEWPORT_OBJECT_KEYS) {
            return Err(bad_input_pointer_err(format!("/{flat_key}"), format!("`{method}` cannot combine top-level `{flat_key}` with `{nest_key}`")));
        }
        (nested, prefix)
    } else {
        (params, String::new())
    };

    reject_duplicate_aliases(vp_obj, &ptr_prefix, &["logical_width", "width", "width_pt", "width_px"], method)?;
    reject_duplicate_aliases(vp_obj, &ptr_prefix, &["logical_height", "height", "height_pt", "height_px"], method)?;
    reject_duplicate_aliases(vp_obj, &ptr_prefix, &["scale_factor", "scale", "dpi"], method)?;

    let w_key = first_non_null_key(vp_obj, &["logical_width", "width", "width_pt", "width_px"]).unwrap_or("logical_width");
    let h_key = first_non_null_key(vp_obj, &["logical_height", "height", "height_pt", "height_px"]).unwrap_or("logical_height");
    let s_key = first_non_null_key(vp_obj, &["scale_factor", "scale"]).unwrap_or("scale_factor");

    let w = opt_finite_f64_param(vp_obj, &["logical_width", "width", "width_pt", "width_px"])
        .map_err(|m| bad_input_pointer_err(format!("{ptr_prefix}/{w_key}"), m))?
        .unwrap_or(1024.0);
    let h = opt_finite_f64_param(vp_obj, &["logical_height", "height", "height_pt", "height_px"])
        .map_err(|m| bad_input_pointer_err(format!("{ptr_prefix}/{h_key}"), m))?
        .unwrap_or(640.0);
    if !(160.0..=16384.0).contains(&w) {
        return Err(bad_input_pointer_err(format!("{ptr_prefix}/{w_key}"), format!("viewport width ({w}) out of allowed bounds [160, 16384]")));
    }
    if !(120.0..=16384.0).contains(&h) {
        return Err(bad_input_pointer_err(format!("{ptr_prefix}/{h_key}"), format!("viewport height ({h}) out of allowed bounds [120, 16384]")));
    }
    let scale = if has_non_null_key(vp_obj, "dpi") {
        let dpi = parse_bounded_u32(vp_obj.get("dpi"), 96, 72, 600, "dpi").map_err(|m| bad_input_pointer_err(format!("{ptr_prefix}/dpi"), m))?;
        f64::from(dpi) / 96.0
    } else {
        opt_finite_f64_param(vp_obj, &["scale_factor", "scale"])
            .map_err(|m| bad_input_pointer_err(format!("{ptr_prefix}/{s_key}"), m))?
            .unwrap_or(1.0)
    };
    if !(0.5..=8.0).contains(&scale) {
        return Err(bad_input_pointer_err(
            format!("{ptr_prefix}/{s_key}"),
            format!("viewport scale factor ({scale}) out of allowed bounds [0.5, 8.0]"),
        ));
    }
    Ok(ViewportMetrics::new(w, h, scale))
}

fn parse_modifiers_from_params(params: &Value, method: &str) -> Result<KeyModifiers, EngineError> {
    if has_non_null_key(params, "modifiers") {
        if let Some(flat_key) = first_non_null_key(params, MODIFIER_KEYS) {
            return Err(bad_input_pointer_err(format!("/{flat_key}"), format!("`{method}` cannot combine top-level `{flat_key}` with `modifiers`")));
        }
        let nested = params.get("modifiers").unwrap_or(&Value::Null);
        if let Some(arr) = nested.as_array() {
            let mut mods = KeyModifiers::default();
            for (idx, item) in arr.iter().enumerate() {
                let Some(tok) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                    return Err(bad_input_pointer_err(
                        format!("/modifiers/{idx}"),
                        format!("`modifiers[{idx}]` must be a non-empty modifier string"),
                    ));
                };
                match tok.to_ascii_lowercase().as_str() {
                    "shift" => mods.shift = true,
                    "ctrl" | "control" => mods.ctrl = true,
                    "alt" | "option" => mods.alt = true,
                    "meta" | "cmd" | "command" => mods.meta = true,
                    other => {
                        return Err(bad_input_pointer_err(
                            format!("/modifiers/{idx}"),
                            format!("unsupported modifier `{other}`; expected shift, ctrl, alt, or meta/cmd"),
                        ));
                    }
                }
            }
            return Ok(mods);
        }
        let Some(map) = nested.as_object() else {
            return Err(bad_input_pointer_err("/modifiers", "`modifiers` must be a JSON object or array of modifier names"));
        };
        reject_unknown_keys_in_object(map, method, "/modifiers", MODIFIER_KEYS)?;
        reject_duplicate_aliases(nested, "/modifiers", &["meta", "cmd", "command"], method)?;
        let meta_key = first_non_null_key(nested, &["meta", "cmd", "command"]).unwrap_or("meta");
        return Ok(KeyModifiers {
            shift: opt_bool_param(nested, &["shift"]).map_err(|m| bad_input_pointer_err("/modifiers/shift", m))?.unwrap_or(false),
            ctrl: opt_bool_param(nested, &["ctrl"]).map_err(|m| bad_input_pointer_err("/modifiers/ctrl", m))?.unwrap_or(false),
            alt: opt_bool_param(nested, &["alt"]).map_err(|m| bad_input_pointer_err("/modifiers/alt", m))?.unwrap_or(false),
            meta: opt_bool_param(nested, &["meta", "cmd", "command"])
                .map_err(|m| bad_input_pointer_err(format!("/modifiers/{meta_key}"), m))?
                .unwrap_or(false),
        });
    }
    reject_duplicate_aliases(params, "", &["meta", "cmd", "command"], method)?;
    let meta_key = first_non_null_key(params, &["meta", "cmd", "command"]).unwrap_or("meta");
    Ok(KeyModifiers {
        shift: opt_bool_param(params, &["shift"]).map_err(|m| bad_input_pointer_err("/shift", m))?.unwrap_or(false),
        ctrl: opt_bool_param(params, &["ctrl"]).map_err(|m| bad_input_pointer_err("/ctrl", m))?.unwrap_or(false),
        alt: opt_bool_param(params, &["alt"]).map_err(|m| bad_input_pointer_err("/alt", m))?.unwrap_or(false),
        meta: opt_bool_param(params, &["meta", "cmd", "command"]).map_err(|m| bad_input_pointer_err(format!("/{meta_key}"), m))?.unwrap_or(false),
    })
}

/// Parsed and validated `ui.inspect` parameters.
pub struct ParsedInspectParams<'a> {
    pub scope: Option<&'a str>,
    pub include_bounds: bool,
    pub metrics: ViewportMetrics,
}

/// Parse and validate `ui.inspect` request parameters.
///
/// # Errors
/// Returns [`EngineError`] with `ErrorCode::BadInput` on malformed, unknown, or unsupported parameters.
pub fn parse_inspect_params(params: &Value) -> Result<ParsedInspectParams<'_>, EngineError> {
    require_params_object_or_null(params, "ui.inspect").map_err(bad_input_err)?;
    reject_unknown_keys(params, "ui.inspect", INSPECT_ALLOWED_KEYS)?;
    let scope = opt_non_empty_str_param(params, &["scope"]).map_err(|m| bad_input_pointer_err("/scope", m))?;
    if let Some(raw_scope) = scope
        && !VALID_INSPECT_SCOPES.iter().any(|allowed| raw_scope.eq_ignore_ascii_case(allowed))
    {
        return Err(bad_input_pointer_err(
            "/scope",
            format!("unsupported `ui.inspect` scope `{raw_scope}`; expected one of: {}", VALID_INSPECT_SCOPES.join(", ")),
        ));
    }
    let include_bounds = opt_bool_param(params, &["include_bounds"]).map_err(|m| bad_input_pointer_err("/include_bounds", m))?.unwrap_or(true);
    let metrics = parse_viewport_metrics_from_params(params, "ui.inspect")?;
    Ok(ParsedInspectParams { scope, include_bounds, metrics })
}

/// Return `true` when `params` specifies any non-null viewport/metrics container or flat viewport
/// override key (`width`, `logical_width`, `height`, `logical_height`, `scale_factor`, `dpi`, etc.).
#[must_use]
pub fn has_explicit_viewport_override(params: &Value) -> bool {
    has_non_null_key(params, "viewport") || has_non_null_key(params, "metrics") || first_non_null_key(params, VIEWPORT_OBJECT_KEYS).is_some()
}

/// Parsed and validated `ui.screenshot` parameters.
pub struct ParsedScreenshotParams<'a> {
    pub region_raw: &'a str,
    pub region: ScreenshotRegionTarget,
    pub width_px: u32,
    pub height_px: u32,
    pub dpi: u16,
    pub path: Option<&'a str>,
}

/// Parse and validate `ui.screenshot` parameters using caller-supplied default dimensions and DPI.
///
/// # Errors
/// Returns [`EngineError`] with `ErrorCode::BadInput` on malformed, unknown, conflicting, or
/// out-of-range parameters.
pub fn parse_screenshot_params_with_defaults(
    params: &Value,
    default_width_px: u32,
    default_height_px: u32,
    default_dpi: u16,
) -> Result<ParsedScreenshotParams<'_>, EngineError> {
    require_params_object_or_null(params, "ui.screenshot").map_err(bad_input_err)?;
    reject_unknown_keys(params, "ui.screenshot", SCREENSHOT_ALLOWED_KEYS)?;
    reject_duplicate_aliases(params, "", &["region", "target"], "ui.screenshot")?;
    if has_non_null_key(params, "dpi") && has_non_null_key(params, "scale_factor") {
        return Err(bad_input_pointer_err("/scale_factor", "`ui.screenshot` cannot specify both `dpi` and `scale_factor`"));
    }
    let region_key = first_non_null_key(params, &["region", "target"]).unwrap_or("region");
    let region_raw = opt_non_empty_str_param(params, &["region", "target"])
        .map_err(|m| bad_input_pointer_err(format!("/{region_key}"), m))?
        .unwrap_or("full_window");
    let region = match region_raw.to_ascii_lowercase().as_str() {
        "full_window" | "full" | "window" | "workspace" | "viewport" => ScreenshotRegionTarget::FullWindow,
        "canvas" => ScreenshotRegionTarget::Canvas,
        "dialog" => ScreenshotRegionTarget::Dialog,
        other => return Err(bad_input_pointer_err(format!("/{region_key}"), format!("unsupported screenshot region `{other}`"))),
    };
    let width_px =
        parse_bounded_u32(params.get("width_px"), default_width_px, 64, 4096, "width_px").map_err(|m| bad_input_pointer_err("/width_px", m))?;
    let height_px =
        parse_bounded_u32(params.get("height_px"), default_height_px, 64, 4096, "height_px").map_err(|m| bad_input_pointer_err("/height_px", m))?;
    let default_dpi_u32 = u32::from(default_dpi).clamp_or_lo(72, 600);
    let dpi_u32 = if has_non_null_key(params, "dpi") {
        parse_bounded_u32(params.get("dpi"), default_dpi_u32, 72, 600, "dpi").map_err(|m| bad_input_pointer_err("/dpi", m))?
    } else if let Some(sf) = opt_finite_f64_param(params, &["scale_factor"]).map_err(|m| bad_input_pointer_err("/scale_factor", m))? {
        if !(0.5..=6.0).contains(&sf) {
            return Err(bad_input_pointer_err("/scale_factor", format!("`scale_factor` ({sf}) must be within 0.5..=6.0")));
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let computed = (96.0 * sf).round() as u32;
        computed.clamp_or_lo(72, 600)
    } else {
        default_dpi_u32
    };
    let dpi = u16::try_from(dpi_u32).unwrap_or(default_dpi);
    let path = opt_non_empty_str_param(params, &["path"]).map_err(|m| bad_input_pointer_err("/path", m))?;
    if path.is_some_and(|s| s.contains('\0')) {
        return Err(bad_input_pointer_err("/path", "`path` must not contain NUL bytes"));
    }
    Ok(ParsedScreenshotParams { region_raw, region, width_px, height_px, dpi, path })
}

/// Parse and validate `ui.screenshot` parameters with offscreen default dimensions (`1280x800 @ 144 DPI`).
///
/// # Errors
/// Returns [`EngineError`] with `ErrorCode::BadInput` on malformed, unknown, conflicting, or
/// out-of-range parameters.
pub fn parse_screenshot_params(params: &Value) -> Result<ParsedScreenshotParams<'_>, EngineError> {
    parse_screenshot_params_with_defaults(params, 1280, 800, 144)
}

fn extract_menu_path_param(params: &Value) -> Result<Option<(String, Vec<String>)>, EngineError> {
    let key = first_non_null_key(params, &["path", "menu_path"]);
    let Some(key) = key else {
        return Ok(None);
    };
    let val = params.get(key).unwrap_or(&Value::Null);
    match val {
        Value::Null => Ok(None),
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Err(bad_input_pointer_err(format!("/{key}"), format!("`{key}` must be a non-empty string")));
            }
            Ok(Some((trimmed.to_owned(), Vec::new())))
        }
        Value::Array(arr) => {
            if arr.is_empty() {
                return Err(bad_input_pointer_err(format!("/{key}"), format!("`{key}` array must not be empty")));
            }
            let mut segs = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| bad_input_pointer_err(format!("/{key}"), format!("`{key}` must be a string")))?;
                segs.push(s.to_owned());
            }
            Ok(Some((segs.join("/"), segs)))
        }
        _ => Err(bad_input_pointer_err(format!("/{key}"), format!("`{key}` must be a string"))),
    }
}

pub(super) struct ParsedInvokeMenuParams<'a> {
    pub explicit_cmd: Option<&'a str>,
    pub menu_path: Option<(String, Vec<String>)>,
    pub explicit_params: Option<&'a Value>,
}

pub(super) fn parse_invoke_menu_params(params: &Value) -> Result<ParsedInvokeMenuParams<'_>, EngineError> {
    require_params_object_or_null(params, "ui.invoke_menu").map_err(bad_input_err)?;
    reject_unknown_keys(params, "ui.invoke_menu", INVOKE_MENU_ALLOWED_KEYS)?;
    reject_duplicate_aliases(params, "", &["command_id", "command"], "ui.invoke_menu")?;
    reject_duplicate_aliases(params, "", &["path", "menu_path"], "ui.invoke_menu")?;

    let cmd_key = first_non_null_key(params, &["command_id", "command"]).unwrap_or("command_id");
    let explicit_cmd = opt_non_empty_str_param(params, &["command_id", "command"]).map_err(|m| bad_input_pointer_err(format!("/{cmd_key}"), m))?;
    let menu_path = extract_menu_path_param(params)?;
    if explicit_cmd.is_some() && menu_path.is_some() {
        let path_key = first_non_null_key(params, &["path", "menu_path"]).unwrap_or("path");
        return Err(bad_input_pointer_err(format!("/{path_key}"), format!("`ui.invoke_menu` cannot specify both `{cmd_key}` and `{path_key}`")));
    }
    let explicit_params = match params.get("params") {
        None | Some(Value::Null) => None,
        Some(Value::Object(map)) if map.is_empty() => None,
        Some(v @ Value::Object(_)) => Some(v),
        Some(_) => return Err(bad_input_pointer_err("/params", "`params` must be a JSON object")),
    };
    Ok(ParsedInvokeMenuParams { explicit_cmd, menu_path, explicit_params })
}

/// Parsed and validated `ui.pointer_gesture` parameters.
pub struct ParsedPointerGestureParams<'a> {
    pub kind: String,
    pub button: egui::PointerButton,
    pub egui_mods: Modifiers,
    pub metrics: ViewportMetrics,
    pub widget_id: Option<&'a str>,
    pub to_widget_id: Option<&'a str>,
    pub explicit_xy: Option<(f64, f64)>,
    pub to_xy: Option<(f64, f64)>,
    pub scale_delta: f64,
    pub delta_xy: (f64, f64),
}

/// Parse and validate `ui.pointer_gesture` request parameters.
///
/// # Errors
/// Returns [`EngineError`] on invalid actions, buttons, coordinates, unknown keys, inapplicable
/// mode fields, or target ambiguity.
pub fn parse_pointer_gesture_params(params: &Value, default_scroll_dy: f64) -> Result<ParsedPointerGestureParams<'_>, EngineError> {
    require_params_object_or_null(params, "ui.pointer_gesture").map_err(bad_input_err)?;
    reject_unknown_keys(params, "ui.pointer_gesture", POINTER_GESTURE_ALLOWED_KEYS)?;
    reject_duplicate_aliases(params, "", &["kind", "action", "gesture"], "ui.pointer_gesture")?;
    reject_duplicate_aliases(params, "", &["widget_id", "target_id"], "ui.pointer_gesture")?;
    reject_duplicate_aliases(params, "", &["to_widget_id", "end_widget_id"], "ui.pointer_gesture")?;
    reject_duplicate_aliases(params, "", &["to_x", "end_x"], "ui.pointer_gesture")?;
    reject_duplicate_aliases(params, "", &["to_y", "end_y"], "ui.pointer_gesture")?;
    reject_duplicate_aliases(params, "", &["hover_fraction_x", "fraction_x"], "ui.pointer_gesture")?;

    let kind_key = first_non_null_key(params, &["kind", "action", "gesture"]).unwrap_or("kind");
    let kind = opt_non_empty_str_param(params, &["kind", "action", "gesture"])
        .map_err(|m| bad_input_pointer_err(format!("/{kind_key}"), m))?
        .unwrap_or("click")
        .to_ascii_lowercase();
    if !matches!(kind.as_str(), "click" | "double_click" | "right_click" | "hover" | "move" | "scroll" | "wheel" | "drag" | "pinch") {
        return Err(bad_input_pointer_err(format!("/{kind_key}"), format!("unsupported pointer gesture kind `{kind}`")));
    }

    let button_supplied = has_non_null_key(params, "button");
    if button_supplied && !matches!(kind.as_str(), "click" | "double_click" | "drag") {
        return Err(bad_input_pointer_err("/button", format!("`button` does not apply to `{kind}` gestures")));
    }
    let button_str = opt_non_empty_str_param(params, &["button"]).map_err(|m| bad_input_pointer_err("/button", m))?.unwrap_or("primary");
    let button = parse_pointer_button_str(button_str)?;

    let key_mods = parse_modifiers_from_params(params, "ui.pointer_gesture")?;
    let egui_mods = to_egui_modifiers(key_mods);
    let metrics = parse_viewport_metrics_from_params(params, "ui.pointer_gesture")?;

    let wid_key = first_non_null_key(params, &["widget_id", "target_id"]).unwrap_or("widget_id");
    let widget_id = opt_non_empty_str_param(params, &["widget_id", "target_id"]).map_err(|m| bad_input_pointer_err(format!("/{wid_key}"), m))?;
    let to_wid_key = first_non_null_key(params, &["to_widget_id", "end_widget_id"]).unwrap_or("to_widget_id");
    let to_widget_id =
        opt_non_empty_str_param(params, &["to_widget_id", "end_widget_id"]).map_err(|m| bad_input_pointer_err(format!("/{to_wid_key}"), m))?;

    let ensure_f32_coord = |v: f64, name: &str| -> Result<f64, EngineError> {
        if !v.is_finite() || v.abs() > f64::from(f32::MAX) {
            return Err(bad_input_pointer_err(format!("/{name}"), format!("`{name}` ({v}) exceeds finite f32 coordinate range")));
        }
        Ok(v)
    };
    let explicit_x =
        opt_finite_f64_param(params, &["x"]).map_err(|m| bad_input_pointer_err("/x", m))?.map(|v| ensure_f32_coord(v, "x")).transpose()?;
    let explicit_y =
        opt_finite_f64_param(params, &["y"]).map_err(|m| bad_input_pointer_err("/y", m))?.map(|v| ensure_f32_coord(v, "y")).transpose()?;
    if explicit_x.is_some() != explicit_y.is_some() {
        let missing = if explicit_x.is_none() { "/x" } else { "/y" };
        return Err(bad_input_pointer_err(missing, "both `x` and `y` coordinates are required when targeting by coordinates"));
    }
    if widget_id.is_some() && explicit_x.is_some() {
        return Err(bad_input_pointer_err("/x", "ambiguous pointer gesture target: specify either `widget_id` or `x`/`y` coordinates, not both"));
    }
    if widget_id.is_none() && explicit_x.is_none() {
        return Err(bad_input_err("ui.pointer_gesture requires either `widget_id` or finite `x`/`y` coordinates"));
    }

    if let Some(hover_key) = first_non_null_key(params, &["hover_fraction_x", "fraction_x", "hover_n"]) {
        if !matches!(kind.as_str(), "hover" | "move") {
            return Err(bad_input_pointer_err(
                format!("/{hover_key}"),
                format!("`{hover_key}` applies only to `hover`/`move` gestures (got `{kind}`)"),
            ));
        }
        if widget_id != Some("power.curve_hover") {
            return Err(bad_input_pointer_err(
                format!("/{hover_key}"),
                format!("`{hover_key}` applies only when `widget_id` is `power.curve_hover`"),
            ));
        }
        let _ = opt_finite_f64_param(params, &["hover_fraction_x", "fraction_x"]).map_err(|m| bad_input_pointer_err(format!("/{hover_key}"), m))?;
        let _ = opt_finite_f64_param(params, &["hover_n"]).map_err(|m| bad_input_pointer_err("/hover_n", m))?;
    }

    let is_scroll = matches!(kind.as_str(), "scroll" | "wheel");
    if !is_scroll && let Some(delta_key) = first_non_null_key(params, &["delta_x", "delta_y"]) {
        return Err(bad_input_pointer_err(
            format!("/{delta_key}"),
            format!("`{delta_key}` applies only to `scroll`/`wheel` gestures (got `{kind}`)"),
        ));
    }
    let dx =
        ensure_f32_coord(opt_finite_f64_param(params, &["delta_x"]).map_err(|m| bad_input_pointer_err("/delta_x", m))?.unwrap_or(0.0), "delta_x")?;
    let dy = ensure_f32_coord(
        opt_finite_f64_param(params, &["delta_y"])
            .map_err(|m| bad_input_pointer_err("/delta_y", m))?
            .unwrap_or(if !has_non_null_key(params, "delta_x") { default_scroll_dy } else { 0.0 }),
        "delta_y",
    )?;

    if kind != "pinch" && has_non_null_key(params, "scale_delta") {
        return Err(bad_input_pointer_err("/scale_delta", format!("`scale_delta` applies only to `pinch` gestures (got `{kind}`)")));
    }
    let scale_delta = opt_finite_f64_param(params, &["scale_delta"]).map_err(|m| bad_input_pointer_err("/scale_delta", m))?.unwrap_or(1.0);
    if kind == "pinch" && (!scale_delta.is_finite() || scale_delta <= 0.0) {
        return Err(bad_input_pointer_err("/scale_delta", "`scale_delta` must be a positive finite number"));
    }

    let end_x_key = first_non_null_key(params, &["to_x", "end_x"]).unwrap_or("to_x");
    let end_y_key = first_non_null_key(params, &["to_y", "end_y"]).unwrap_or("to_y");
    if kind != "drag"
        && let Some(drag_key) = first_non_null_key(params, &["to_widget_id", "end_widget_id", "to_x", "end_x", "to_y", "end_y"])
    {
        return Err(bad_input_pointer_err(format!("/{drag_key}"), format!("`{drag_key}` applies only to `drag` gestures (got `{kind}`)")));
    }
    let end_x = opt_finite_f64_param(params, &["to_x", "end_x"])
        .map_err(|m| bad_input_pointer_err(format!("/{end_x_key}"), m))?
        .map(|v| ensure_f32_coord(v, end_x_key))
        .transpose()?;
    let end_y = opt_finite_f64_param(params, &["to_y", "end_y"])
        .map_err(|m| bad_input_pointer_err(format!("/{end_y_key}"), m))?
        .map(|v| ensure_f32_coord(v, end_y_key))
        .transpose()?;
    if end_x.is_some() != end_y.is_some() {
        let missing = if end_x.is_none() { "/to_x" } else { "/to_y" };
        return Err(bad_input_pointer_err(missing, "both `to_x`/`end_x` and `to_y`/`end_y` must be provided together for `drag`"));
    }
    let to_xy = end_x.zip(end_y);
    if to_widget_id.is_some() && to_xy.is_some() {
        return Err(bad_input_pointer_err(
            format!("/{end_x_key}"),
            "ambiguous drag destination: specify either `to_widget_id` or `to_x`/`to_y`, not both",
        ));
    }
    if kind == "drag" && to_xy.is_none() && to_widget_id.is_none() {
        return Err(bad_input_err("`drag` gesture requires `to_x`/`to_y` (or `end_x`/`end_y`) or `to_widget_id`"));
    }
    Ok(ParsedPointerGestureParams {
        kind,
        button,
        egui_mods,
        metrics,
        widget_id,
        to_widget_id,
        explicit_xy: explicit_x.zip(explicit_y),
        to_xy,
        scale_delta,
        delta_xy: (dx, dy),
    })
}

/// Parsed and validated `ui.type_text` parameters.
pub struct ParsedTypeTextParams<'a> {
    pub text: &'a str,
    pub clear_param: Option<bool>,
    pub submit: bool,
    pub widget_id: Option<&'a str>,
    pub metrics: ViewportMetrics,
}

/// Parse and validate `ui.type_text` request parameters.
///
/// # Errors
/// Returns [`EngineError`] on invalid types, unknown/conflicting keys, or missing `text`.
pub fn parse_type_text_params(params: &Value) -> Result<ParsedTypeTextParams<'_>, EngineError> {
    require_params_object_or_null(params, "ui.type_text").map_err(bad_input_err)?;
    reject_unknown_keys(params, "ui.type_text", TYPE_TEXT_ALLOWED_KEYS)?;
    reject_duplicate_aliases(params, "", &["clear_first", "clear_existing", "replace"], "ui.type_text")?;
    reject_duplicate_aliases(params, "", &["submit", "commit_enter", "press_enter"], "ui.type_text")?;
    reject_duplicate_aliases(params, "", &["widget_id", "target_widget_id"], "ui.type_text")?;

    let text = opt_str_param(params, &["text"])
        .map_err(|m| bad_input_pointer_err("/text", m))?
        .ok_or_else(|| bad_input_pointer_err("/text", "`ui.type_text` requires string `text`"))?;
    let clear_key = first_non_null_key(params, &["clear_first", "clear_existing", "replace"]).unwrap_or("clear_first");
    let clear_param =
        opt_bool_param(params, &["clear_first", "clear_existing", "replace"]).map_err(|m| bad_input_pointer_err(format!("/{clear_key}"), m))?;
    let submit_key = first_non_null_key(params, &["submit", "commit_enter", "press_enter"]).unwrap_or("submit");
    let submit = opt_bool_param(params, &["submit", "commit_enter", "press_enter"])
        .map_err(|m| bad_input_pointer_err(format!("/{submit_key}"), m))?
        .unwrap_or(false);
    let wid_key = first_non_null_key(params, &["widget_id", "target_widget_id"]).unwrap_or("widget_id");
    let widget_id =
        opt_non_empty_str_param(params, &["widget_id", "target_widget_id"]).map_err(|m| bad_input_pointer_err(format!("/{wid_key}"), m))?;
    let metrics = parse_viewport_metrics_from_params(params, "ui.type_text")?;
    Ok(ParsedTypeTextParams { text, clear_param, submit, widget_id, metrics })
}

/// Parsed and validated `ui.press_key` parameters.
pub struct ParsedPressKeyParams<'a> {
    pub key_raw: &'a str,
    pub key: Key,
    pub modifiers: Modifiers,
    pub repeat: bool,
    pub metrics: ViewportMetrics,
}

/// Parse and validate `ui.press_key` request parameters.
///
/// # Errors
/// Returns [`EngineError`] on missing/unsupported key, unknown keys, or invalid modifiers/viewport.
pub fn parse_press_key_params(params: &Value) -> Result<ParsedPressKeyParams<'_>, EngineError> {
    require_params_object_or_null(params, "ui.press_key").map_err(bad_input_err)?;
    reject_unknown_keys(params, "ui.press_key", PRESS_KEY_ALLOWED_KEYS)?;
    let key_raw = opt_non_empty_str_param(params, &["key"])
        .map_err(|m| bad_input_pointer_err("/key", m))?
        .ok_or_else(|| bad_input_pointer_err("/key", "`ui.press_key` requires non-empty `key`"))?;
    let key = parse_egui_key(key_raw).ok_or_else(|| bad_input_pointer_err("/key", format!("unsupported key `{key_raw}`")))?;
    let key_mods = parse_modifiers_from_params(params, "ui.press_key")?;
    let modifiers = to_egui_modifiers(key_mods);
    let repeat = opt_bool_param(params, &["repeat"]).map_err(|m| bad_input_pointer_err("/repeat", m))?.unwrap_or(false);
    let metrics = parse_viewport_metrics_from_params(params, "ui.press_key")?;
    Ok(ParsedPressKeyParams { key_raw, key, modifiers, repeat, metrics })
}

/// Target parsed from `ui.switch_tab` parameters.
pub enum ParsedSwitchTabTarget<'a> {
    Sheet(&'a str),
    Tab(&'a str),
}

/// Parsed and validated `ui.switch_tab` parameters.
pub struct ParsedSwitchTabParams<'a> {
    pub target: ParsedSwitchTabTarget<'a>,
    pub metrics: ViewportMetrics,
}

fn parse_tab_target_str_or_index(params: &Value) -> Result<Option<&str>, EngineError> {
    let Some(obj) = params.as_object() else {
        return Ok(None);
    };
    for key in ["tab_id", "tab", "tab_index", "widget_id", "id"] {
        let Some(val) = obj.get(key) else {
            continue;
        };
        if val.is_null() {
            continue;
        }
        if let Some(s) = val.as_str() {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Err(bad_input_pointer_err(format!("/{key}"), format!("`{key}` must be a non-empty string or non-negative integer")));
            }
            return Ok(Some(trimmed));
        }
        if let Some(idx_u64) = val.as_u64() {
            let idx = usize::try_from(idx_u64).map_err(|_| bad_input_pointer_err(format!("/{key}"), format!("`{key}` index out of range")))?;
            let static_str = NUMERIC_TAB_INDICES.get(idx).copied().ok_or_else(|| {
                bad_input_pointer_err(
                    format!("/{key}"),
                    format!("`{key}` index {idx} exceeds supported tab range (0..{})", NUMERIC_TAB_INDICES.len()),
                )
            })?;
            return Ok(Some(static_str));
        }
        return Err(bad_input_pointer_err(format!("/{key}"), format!("`{key}` must be a non-empty string or non-negative integer")));
    }
    Ok(None)
}

/// Parse and validate `ui.switch_tab` request parameters.
///
/// # Errors
/// Returns [`EngineError`] if neither `sheet_id` nor `tab_id`/`tab` is present, if conflicting
/// targets or unknown keys are supplied, or if viewport metrics are invalid.
pub fn parse_switch_tab_params(params: &Value) -> Result<ParsedSwitchTabParams<'_>, EngineError> {
    require_params_object_or_null(params, "ui.switch_tab").map_err(bad_input_err)?;
    reject_unknown_keys(params, "ui.switch_tab", SWITCH_TAB_ALLOWED_KEYS)?;
    let tab_keys = &["tab_id", "tab", "tab_index", "widget_id", "id"];
    reject_duplicate_aliases(params, "", tab_keys, "ui.switch_tab")?;
    let metrics = parse_viewport_metrics_from_params(params, "ui.switch_tab")?;
    let sheet_id = opt_non_empty_str_param(params, &["sheet_id"]).map_err(|m| bad_input_pointer_err("/sheet_id", m))?;
    let tab_id = parse_tab_target_str_or_index(params)?;
    if let Some(sid) = sheet_id {
        if tab_id.is_some() {
            let tab_key = first_non_null_key(params, tab_keys).unwrap_or("tab");
            return Err(bad_input_pointer_err(format!("/{tab_key}"), format!("`ui.switch_tab` cannot specify both `sheet_id` and `{tab_key}`")));
        }
        return Ok(ParsedSwitchTabParams { target: ParsedSwitchTabTarget::Sheet(sid), metrics });
    }
    let tab_id = tab_id.ok_or_else(|| bad_input_err("`ui.switch_tab` requires non-empty `tab_id`, `tab`, or `sheet_id`"))?;
    Ok(ParsedSwitchTabParams { target: ParsedSwitchTabTarget::Tab(tab_id), metrics })
}
