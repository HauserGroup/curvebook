//! Interactive `egui` input synthesis, widget resolution, and `ui.*` control action dispatch (`R15.1`–`R15.5`).

use curvebook_doc::{ErrorCode, TableArchetype};
use curvebook_engine::{EngineError, cmd};
use curvebook_math::SafeClamp;
use curvebook_render::{RenderTargetSpec, encode_png};
use egui::{Key, Modifiers, Pos2, Vec2};
use serde_json::{Value, json};

use super::snapshot::{BUTTON_ACTION_ALIASES, entry_belongs_to_scope};
use super::{
    HybridCoexistenceArbiter, acquire_headless_egui_ctx, build_ui_tree_snapshot_from_egui, configure_offscreen_egui_ctx, inspect_live_egui_snapshot,
    step_egui_shell_with_events, step_headless_batches, store_headless_egui_time,
};
use crate::UiApp;
use crate::control_io::host_routing::contextual_command_params;
use crate::control_io::{
    dispatch_ui_command_as_ui, opt_bool_param, opt_finite_f64_param, opt_non_empty_str_param, opt_str_param, parse_bounded_u32,
    require_params_object_or_null,
};
use crate::dialogs_canvas::ActiveDialog;
use crate::egui_shell::{FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, Tokens, UiIntent, UiIntentOutcome};
use crate::grid_view::{parse_grid_cell_widget_id, parse_x_cell_widget_id};
use crate::inspect::ScreenshotRegionTarget;
use crate::interaction::{KeyModifiers, UiEventOutcome, ViewportMetrics};
use crate::menus::{CuratedMenuNode, UI_COMMANDS, command_tooltip, curated_menu_bar};

/// Convert CurveBook [`KeyModifiers`] to `egui::Modifiers`.
#[must_use]
pub const fn to_egui_modifiers(m: KeyModifiers) -> Modifiers {
    Modifiers { alt: m.alt, ctrl: m.ctrl, shift: m.shift, mac_cmd: m.meta, command: m.meta || m.ctrl }
}

/// Convert CurveBook [`crate::interaction::PointerButton`] to `egui::PointerButton`.
#[must_use]
pub const fn to_egui_pointer_button(button: crate::interaction::PointerButton) -> egui::PointerButton {
    match button {
        crate::interaction::PointerButton::Primary => egui::PointerButton::Primary,
        crate::interaction::PointerButton::Secondary => egui::PointerButton::Secondary,
        crate::interaction::PointerButton::Middle => egui::PointerButton::Middle,
    }
}

fn parse_pointer_button_str(button: &str) -> Result<egui::PointerButton, EngineError> {
    match button.trim().to_ascii_lowercase().as_str() {
        "primary" | "left" => Ok(egui::PointerButton::Primary),
        "secondary" | "right" => Ok(egui::PointerButton::Secondary),
        "middle" => Ok(egui::PointerButton::Middle),
        other => Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported pointer button `{other}`"))),
    }
}

pub(super) const ALPHA_KEYS: [(Key, &str); 26] = [
    (Key::A, "A"),
    (Key::B, "B"),
    (Key::C, "C"),
    (Key::D, "D"),
    (Key::E, "E"),
    (Key::F, "F"),
    (Key::G, "G"),
    (Key::H, "H"),
    (Key::I, "I"),
    (Key::J, "J"),
    (Key::K, "K"),
    (Key::L, "L"),
    (Key::M, "M"),
    (Key::N, "N"),
    (Key::O, "O"),
    (Key::P, "P"),
    (Key::Q, "Q"),
    (Key::R, "R"),
    (Key::S, "S"),
    (Key::T, "T"),
    (Key::U, "U"),
    (Key::V, "V"),
    (Key::W, "W"),
    (Key::X, "X"),
    (Key::Y, "Y"),
    (Key::Z, "Z"),
];

pub(super) const DIGIT_KEYS: [(Key, &str); 10] = [
    (Key::Num0, "0"),
    (Key::Num1, "1"),
    (Key::Num2, "2"),
    (Key::Num3, "3"),
    (Key::Num4, "4"),
    (Key::Num5, "5"),
    (Key::Num6, "6"),
    (Key::Num7, "7"),
    (Key::Num8, "8"),
    (Key::Num9, "9"),
];

pub(super) const FUNCTION_KEYS: [(Key, &str, &str); 12] = [
    (Key::F1, "F1", "f1"),
    (Key::F2, "F2", "f2"),
    (Key::F3, "F3", "f3"),
    (Key::F4, "F4", "f4"),
    (Key::F5, "F5", "f5"),
    (Key::F6, "F6", "f6"),
    (Key::F7, "F7", "f7"),
    (Key::F8, "F8", "f8"),
    (Key::F9, "F9", "f9"),
    (Key::F10, "F10", "f10"),
    (Key::F11, "F11", "f11"),
    (Key::F12, "F12", "f12"),
];

pub(super) const PUNCT_KEYS: [(Key, &str, &[&str]); 11] = [
    (Key::Plus, "+", &["plus", "+"]),
    (Key::Minus, "-", &["minus", "-"]),
    (Key::Equals, "=", &["equals", "="]),
    (Key::Comma, ",", &["comma", ","]),
    (Key::Period, ".", &["period", "."]),
    (Key::Slash, "/", &["slash", "/"]),
    (Key::Backslash, "\\", &["backslash", "\\"]),
    (Key::Semicolon, ";", &["semicolon", ";"]),
    (Key::Quote, "'", &["quote", "'"]),
    (Key::OpenBracket, "[", &["openbracket", "open_bracket", "["]),
    (Key::CloseBracket, "]", &["closebracket", "close_bracket", "]"]),
];

const NAV_KEYS: [(Key, &[&str]); 15] = [
    (Key::Enter, &["enter", "return"]),
    (Key::Escape, &["escape", "esc"]),
    (Key::Tab, &["tab"]),
    (Key::Backspace, &["backspace"]),
    (Key::Delete, &["delete", "del"]),
    (Key::Insert, &["insert", "ins"]),
    (Key::Home, &["home"]),
    (Key::End, &["end"]),
    (Key::PageUp, &["pageup", "page_up"]),
    (Key::PageDown, &["pagedown", "page_down"]),
    (Key::Space, &["space", " "]),
    (Key::ArrowUp, &["arrowup", "arrow_up", "up"]),
    (Key::ArrowDown, &["arrowdown", "arrow_down", "down"]),
    (Key::ArrowLeft, &["arrowleft", "arrow_left", "left"]),
    (Key::ArrowRight, &["arrowright", "arrow_right", "right"]),
];

/// Parse a symbolic key name into `egui::Key` (case-insensitive for named keys and ASCII letters).
#[must_use]
pub fn parse_egui_key(raw: &str) -> Option<Key> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let tok = lower.as_str();
    if let Some((k, _)) = NAV_KEYS.iter().find(|(_, aliases)| aliases.contains(&tok)) {
        return Some(*k);
    }
    if let Some((k, _, _)) = PUNCT_KEYS.iter().find(|(_, _, aliases)| aliases.contains(&tok)) {
        return Some(*k);
    }
    if let Some((k, _, _)) = FUNCTION_KEYS.iter().find(|(_, _, alias)| *alias == tok) {
        return Some(*k);
    }
    if trimmed.len() == 1
        && let Some(b) = trimmed.as_bytes().first().copied()
    {
        if b.is_ascii_alphabetic() {
            return ALPHA_KEYS.get(usize::from(b.to_ascii_uppercase() - b'A')).map(|(k, _)| *k);
        }
        if b.is_ascii_digit() {
            return DIGIT_KEYS.get(usize::from(b - b'0')).map(|(k, _)| *k);
        }
    }
    None
}

/// Drive a real `egui` pointer drag (`start_xy -> end_xy`) across settled shell frames,
/// returning a layout drag outcome when a Page Layout item move/resize commits `layout.setSpec`.
///
/// # Errors
/// Returns [`EngineError`] if any committed engine command fails.
pub fn dispatch_egui_pointer_drag(
    app: &mut UiApp,
    metrics: ViewportMetrics,
    start_xy: [f64; 2],
    end_xy: [f64; 2],
    modifiers: KeyModifiers,
) -> Result<Option<UiEventOutcome>, EngineError> {
    let (ctx, w_pt, h_pt, native_ppp) = configure_offscreen_egui_ctx(app, metrics);
    let geom = (w_pt, h_pt, native_ppp);
    let mut views = app.egui_views.clone();
    let mut meta = FrameInspectMeta::default();
    let egui_mods = to_egui_modifiers(modifiers);

    #[allow(clippy::cast_possible_truncation)]
    let start = Pos2::new(start_xy[0] as f32, start_xy[1] as f32);
    #[allow(clippy::cast_possible_truncation)]
    let end = Pos2::new(end_xy[0] as f32, end_xy[1] as f32);
    let delta = end - start;
    let dist = delta.length();

    let mut step_batches = vec![
        Vec::new(),
        vec![egui::Event::PointerMoved(start)],
        vec![egui::Event::PointerButton { pos: start, button: egui::PointerButton::Primary, pressed: true, modifiers: egui_mods }],
    ];
    if dist > 6.1 {
        let trigger = start + delta.normalized() * (dist - 0.1).min(6.2);
        step_batches.push(vec![egui::Event::PointerMoved(trigger)]);
    }
    step_batches.push(vec![egui::Event::PointerMoved(end)]);
    step_batches.push(vec![egui::Event::PointerButton { pos: end, button: egui::PointerButton::Primary, pressed: false, modifiers: egui_mods }]);

    let mut t = 0.0_f64;
    let mut outcomes = Vec::new();
    for batch in step_batches {
        outcomes = step_egui_shell_with_events(&ctx, app, &mut views, &mut meta, geom, t, batch)?;
        t += 0.02;
    }

    for item in outcomes {
        if let UiIntentOutcome::Engine { command_id, outcome } = item
            && command_id == "layout.setSpec"
        {
            app.interaction.last_logical_pos = Some(end_xy);
            return Ok(Some(UiEventOutcome {
                handled: true,
                action: String::from("layout.item_drag_committed"),
                command_id: Some(command_id),
                command_result: serde_json::to_value(outcome).ok(),
            }));
        }
    }
    Ok(None)
}

fn bad_input_err(msg: impl Into<String>) -> EngineError {
    EngineError::with_code(ErrorCode::BadInput, msg)
}

fn parse_viewport_metrics_from_params(params: &Value) -> Result<ViewportMetrics, EngineError> {
    let vp_obj = params.get("viewport").or_else(|| params.get("metrics")).unwrap_or(params);
    let w = opt_finite_f64_param(vp_obj, &["logical_width", "width", "width_pt"]).map_err(bad_input_err)?.unwrap_or(1024.0);
    let h = opt_finite_f64_param(vp_obj, &["logical_height", "height", "height_pt"]).map_err(bad_input_err)?.unwrap_or(640.0);
    if !(128.0..=16384.0).contains(&w) || !(128.0..=16384.0).contains(&h) {
        return Err(bad_input_err(format!("viewport dimensions ({w}x{h}) out of allowed bounds [128, 16384]")));
    }
    let scale = opt_finite_f64_param(vp_obj, &["scale_factor", "scale"])
        .or_else(|_| opt_finite_f64_param(params, &["scale_factor", "scale"]))
        .map_err(bad_input_err)?
        .unwrap_or(1.0);
    Ok(ViewportMetrics::new(w, h, scale))
}

fn parse_modifiers_from_params(params: &Value) -> Result<KeyModifiers, EngineError> {
    let src = params.get("modifiers").unwrap_or(params);
    Ok(KeyModifiers {
        shift: opt_bool_param(src, &["shift"]).map_err(bad_input_err)?.unwrap_or(false),
        ctrl: opt_bool_param(src, &["ctrl"]).map_err(bad_input_err)?.unwrap_or(false),
        alt: opt_bool_param(src, &["alt"]).map_err(bad_input_err)?.unwrap_or(false),
        meta: opt_bool_param(src, &["meta", "cmd", "command"]).map_err(bad_input_err)?.unwrap_or(false),
    })
}

/// Resolve a canonical or legacy/aliased `widget_id` inside [`FrameInspectMeta`].
#[must_use]
pub fn resolve_widget_rect_in_meta<'a>(meta: &'a FrameInspectMeta, wid: &str) -> Option<&'a FrameInspectNodeMeta> {
    if let Some(hit) = meta.find_by_widget_id(wid) {
        return Some(hit);
    }
    if let Some(rest) = wid.strip_prefix("grid.x.") {
        return meta.find_by_widget_id(&format!("grid.xcell.{rest}"));
    }
    if let Some(rest) = wid.strip_prefix("dialog.button.") {
        if let Some(hit) = meta.find_by_widget_id(&format!("modal.{rest}")) {
            return Some(hit);
        }
        if let Some((_, aliases)) = BUTTON_ACTION_ALIASES.iter().find(|(action, _)| *action == rest)
            && let Some(hit) = aliases.iter().find_map(|alias| meta.find_by_widget_id(alias))
        {
            return Some(hit);
        }
        if rest == "create" {
            return meta.find_by_widget_id("modal.ok");
        }
    }
    if let Some(col_str) = wid.strip_prefix("formula_bar.open_col.") {
        return meta.find_by_widget_id(&format!("mv_formula.role_badge.{col_str}"));
    }
    if wid == "custom_title" {
        return meta.find_by_widget_id("edit.custom_title");
    }
    None
}

/// Resolve the center point (logical `pt`) and enabled state of `wid` inside [`FrameInspectMeta`].
///
/// # Errors
/// Returns [`EngineError`] with `ErrorCode::NotFound` if `wid` is absent.
pub fn resolve_widget_center_in_meta(
    app: &UiApp,
    meta: &FrameInspectMeta,
    metrics: ViewportMetrics,
    wid: &str,
) -> Result<(Pos2, bool, Option<String>), EngineError> {
    resolve_widget_center_pt(app, meta, metrics, wid)
}

fn resolve_widget_center_pt(
    app: &UiApp,
    meta: &FrameInspectMeta,
    metrics: ViewportMetrics,
    wid: &str,
) -> Result<(Pos2, bool, Option<String>), EngineError> {
    if let Some(entry) = resolve_widget_rect_in_meta(meta, wid) {
        return Ok((entry.clipped_rect.center(), entry.enabled, entry.disabled_reason.clone()));
    }
    if wid.starts_with("canvas.point.") {
        let snap = build_ui_tree_snapshot_from_egui(app, meta, None, Some("canvas"), true, metrics);
        if let Some(node) = snap.find_widget(wid)
            && let Some(bounds) = node.bounds
        {
            let scale = meta.scale_factor.max(0.05);
            #[allow(clippy::cast_possible_truncation)]
            let cx = ((bounds[0] + bounds[2] * 0.5) as f32) / scale;
            #[allow(clippy::cast_possible_truncation)]
            let cy = ((bounds[1] + bounds[3] * 0.5) as f32) / scale;
            return Ok((Pos2::new(cx, cy), node.enabled, node.disabled_reason));
        }
    }
    Err(EngineError::with_code(ErrorCode::NotFound, format!("widget `{wid}` not found in current UI tree")))
}

/// Build synthetic `egui` pointer click event batches at `pos`.
#[must_use]
pub fn click_pos_batches(pos: Pos2, button: egui::PointerButton, mods: Modifiers) -> Vec<Vec<egui::Event>> {
    let mut batches = vec![
        vec![egui::Event::ModifiersChanged(mods), egui::Event::PointerMoved(pos)],
        vec![egui::Event::ModifiersChanged(mods), egui::Event::PointerButton { pos, button, pressed: true, modifiers: mods }],
        vec![egui::Event::ModifiersChanged(mods), egui::Event::PointerButton { pos, button, pressed: false, modifiers: mods }],
    ];
    if !mods.is_none() {
        batches.push(vec![egui::Event::ModifiersChanged(Modifiers::NONE)]);
    }
    batches
}

fn drag_pos_batches(start: Pos2, end: Pos2, button: egui::PointerButton, mods: Modifiers) -> Vec<Vec<egui::Event>> {
    let delta = end - start;
    let dist = delta.length();
    let mut batches = vec![
        vec![egui::Event::ModifiersChanged(mods), egui::Event::PointerMoved(start)],
        vec![egui::Event::ModifiersChanged(mods), egui::Event::PointerButton { pos: start, button, pressed: true, modifiers: mods }],
    ];
    if dist > 6.1 {
        let step = (dist - 0.1).min(6.2);
        let trigger = start + delta.normalized() * step;
        batches.push(vec![egui::Event::ModifiersChanged(mods), egui::Event::PointerMoved(trigger)]);
    }
    batches.push(vec![egui::Event::ModifiersChanged(mods), egui::Event::PointerMoved(end)]);
    batches.push(vec![egui::Event::ModifiersChanged(mods), egui::Event::PointerButton { pos: end, button, pressed: false, modifiers: mods }]);
    if !mods.is_none() {
        batches.push(vec![egui::Event::ModifiersChanged(Modifiers::NONE)]);
    }
    batches
}

/// If `app.focus_widget_id` points to an enabled non-grid textbox while `egui` lacks keyboard focus,
/// return its center coordinates so a live host can click-focus it.
#[must_use]
pub fn find_non_grid_textbox_focus_center(app: &UiApp, meta: &FrameInspectMeta, metrics: ViewportMetrics, egui_wants_kb: bool) -> Option<Pos2> {
    if egui_wants_kb {
        return None;
    }
    let fid = app.focus_widget_id.as_deref()?;
    if fid.starts_with("grid.") {
        return None;
    }
    if !meta.find_by_widget_id(fid).is_some_and(|e| matches!(e.role.as_str(), "textbox" | "input" | "textinput" | "searchbox" | "text")) {
        return None;
    }
    resolve_widget_center_pt(app, meta, metrics, fid).ok().and_then(|(pos, enabled, _)| enabled.then_some(pos))
}

fn ensure_egui_focus_if_needed(
    app: &mut UiApp,
    metrics: ViewportMetrics,
) -> Result<(FrameInspectMeta, Option<egui::accesskit::TreeUpdate>), EngineError> {
    let (meta, ak, _) = step_headless_batches(app, metrics, Vec::new())?;
    let wants_kb = app.headless_egui.inner.lock().ok().and_then(|g| g.as_ref().map(|(c, _)| c.egui_wants_keyboard_input())).unwrap_or(false);
    if let Some(pos) = find_non_grid_textbox_focus_center(app, &meta, metrics, wants_kb) {
        let (m2, ak2, _) = step_headless_batches(app, metrics, click_pos_batches(pos, egui::PointerButton::Primary, Modifiers::NONE))?;
        return Ok((m2, ak2));
    }
    Ok((meta, ak))
}

/// Dispatch any of the 7 interactive GUI actions (`ui.inspect`, `ui.screenshot`, `ui.invoke_menu`,
/// `ui.pointer_gesture`, `ui.type_text`, `ui.press_key`, `ui.switch_tab`) through settled
/// `egui::Context::run` passes (`F8`).
///
/// # Errors
/// Returns [`EngineError`] on bad parameters, missing/disabled widgets, invalid actions, or
/// policy/path violations.
pub(crate) fn dispatch_gui_action(app: &mut UiApp, method: &str, params: Value) -> Result<Value, EngineError> {
    require_params_object_or_null(&params, method).map_err(bad_input_err)?;
    match method {
        "ui.inspect" => dispatch_gui_inspect(app, &params),
        "ui.screenshot" => dispatch_gui_screenshot(app, &params),
        "ui.invoke_menu" => dispatch_gui_invoke_menu(app, &params),
        "ui.pointer_gesture" => dispatch_gui_pointer_gesture(app, &params),
        "ui.type_text" => dispatch_gui_type_text(app, &params),
        "ui.press_key" => dispatch_gui_press_key(app, &params),
        "ui.switch_tab" => dispatch_gui_switch_tab(app, &params),
        "ui.answer_dialog" if app.is_human_path_only() => Err(human_path_only_err("direct `ui.answer_dialog` is blocked in human-path-only mode")),
        _ => Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported GUI action `{method}`"))),
    }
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
/// Returns [`EngineError`] with `ErrorCode::BadInput` on malformed parameters.
pub fn parse_inspect_params(params: &Value) -> Result<ParsedInspectParams<'_>, EngineError> {
    require_params_object_or_null(params, "ui.inspect").map_err(bad_input_err)?;
    let scope = opt_non_empty_str_param(params, &["scope"]).map_err(bad_input_err)?;
    let include_bounds = opt_bool_param(params, &["include_bounds"]).map_err(bad_input_err)?.unwrap_or(true);
    let metrics = parse_viewport_metrics_from_params(params)?;
    Ok(ParsedInspectParams { scope, include_bounds, metrics })
}

fn dispatch_gui_inspect(app: &mut UiApp, params: &Value) -> Result<Value, EngineError> {
    let parsed = parse_inspect_params(params)?;
    let snap = inspect_live_egui_snapshot(app, parsed.metrics, parsed.scope, parsed.include_bounds);
    serde_json::to_value(snap).map_err(|e| EngineError::with_code(ErrorCode::InternalError, e.to_string()))
}

fn normalize_menu_token(raw: &str) -> String {
    raw.trim().trim_end_matches("...").trim_end_matches('…').trim().to_ascii_lowercase()
}

fn normalize_menu_path_str(raw: &str) -> String {
    raw.split(['>', '/']).map(normalize_menu_token).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("/")
}

fn strip_ci_prefix<'a>(haystack: &'a str, prefix: &str) -> Option<&'a str> {
    let mut h_chars = haystack.chars();
    for p_ch in prefix.chars() {
        let h_ch = h_chars.next()?;
        if !h_ch.eq_ignore_ascii_case(&p_ch) && h_ch.to_lowercase().ne(p_ch.to_lowercase()) {
            return None;
        }
    }
    Some(h_chars.as_str())
}

fn extract_menu_path_param(params: &Value) -> Result<Option<(String, Vec<String>)>, EngineError> {
    let Some(val) = params.get("path").or_else(|| params.get("menu_path")) else {
        return Ok(None);
    };
    match val {
        Value::Null => Ok(None),
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Err(bad_input_err("`path` must be a non-empty string"));
            }
            Ok(Some((trimmed.to_owned(), Vec::new())))
        }
        Value::Array(arr) => {
            if arr.is_empty() {
                return Err(bad_input_err("`path` array must not be empty"));
            }
            let mut segs = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item.as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| bad_input_err("`path` must be a string"))?;
                segs.push(s.to_owned());
            }
            Ok(Some((segs.join("/"), segs)))
        }
        _ => Err(bad_input_err("`path` must be a string")),
    }
}

fn match_curated_nodes_recursive(
    nodes: &[CuratedMenuNode],
    rem_str: Option<&str>,
    rem_segs: Option<&[String]>,
    norm_full: &str,
) -> Option<&'static str> {
    for node in nodes {
        match node {
            CuratedMenuNode::Separator => {}
            CuratedMenuNode::Action(tip) => {
                if let Some(segs) = rem_segs
                    && segs.len() == 1
                {
                    let seg_norm = normalize_menu_token(&segs[0]);
                    if seg_norm == normalize_menu_token(tip.localized_label) || seg_norm == normalize_menu_token(tip.label) {
                        return Some(tip.command_id);
                    }
                }
                if let Some(rem) = rem_str {
                    let rem_norm = normalize_menu_token(rem);
                    if rem_norm == normalize_menu_token(tip.localized_label) || rem_norm == normalize_menu_token(tip.label) {
                        return Some(tip.command_id);
                    }
                }
                if !tip.menu_path.is_empty() && norm_full == normalize_menu_path_str(tip.menu_path) {
                    return Some(tip.command_id);
                }
            }
            CuratedMenuNode::Submenu { title, children, .. } => {
                let next_segs = rem_segs.and_then(|segs| {
                    if segs.len() >= 2 && normalize_menu_token(&segs[0]) == normalize_menu_token(title) { Some(&segs[1..]) } else { None }
                });
                let title_clean = title.trim_end_matches("...").trim_end_matches('…').trim();
                let next_str = rem_str.and_then(|s| {
                    strip_ci_prefix(s.trim_start(), title).or_else(|| strip_ci_prefix(s.trim_start(), title_clean)).and_then(|after| {
                        let t = after.trim_start();
                        t.strip_prefix('/').or_else(|| t.strip_prefix('>')).map(str::trim_start)
                    })
                });
                if let Some(hit) = match_curated_nodes_recursive(children, next_str, next_segs, norm_full) {
                    return Some(hit);
                }
            }
        }
    }
    None
}

fn resolve_menu_command_by_path(app: &UiApp, raw_path: &str, explicit_segs: &[String]) -> Option<String> {
    let norm_full = normalize_menu_path_str(raw_path);
    for sec in curated_menu_bar(app) {
        let next_segs = (!explicit_segs.is_empty()).then_some(explicit_segs).and_then(|segs| {
            if segs.len() >= 2 && normalize_menu_token(&segs[0]) == normalize_menu_token(sec.title) { Some(&segs[1..]) } else { None }
        });
        let next_str = strip_ci_prefix(raw_path.trim_start(), sec.title).and_then(|after| {
            let t = after.trim_start();
            t.strip_prefix('/').or_else(|| t.strip_prefix('>')).map(str::trim_start)
        });
        if let Some(cmd_id) = match_curated_nodes_recursive(&sec.nodes, next_str, next_segs, &norm_full) {
            return Some(cmd_id.to_owned());
        }
    }

    // R27.6: Retain legacy pre-submenu paths as aliases to the same underlying command IDs.
    match norm_full.as_str() {
        "edit/paste special" | "edit/paste special/paste special" => return Some(String::from("table.paste")),
        "edit/paste transpose" | "edit/paste special/paste transpose" => return Some(String::from("table.pasteTranspose")),
        "edit/paste link" | "edit/paste special/paste link" => return Some(String::from("table.pasteLink")),
        "edit/paste result table" | "edit/paste special/paste result table" => return Some(String::from("edit.pasteResultTable")),
        "edit/paste image" | "edit/paste special/paste image" => return Some(String::from("edit.pasteImage")),
        "edit/exclude cells" | "edit/exclusions/exclude cells" => return Some(String::from("table.excludeCells")),
        "edit/exclude with reason" | "edit/exclusions/exclude with reason" => return Some(String::from("ui.grid.excludeWithReason")),
        "edit/exclusion audit report" | "edit/exclusions/exclusion audit report" => return Some(String::from("table.exclusionAuditReport")),
        "data/freeze sheet" => return Some(String::from("sheet.freeze")),
        "data/unfreeze sheet" => return Some(String::from("sheet.unfreeze")),
        "format/format selected points" | "graph/format selected points" => return Some(String::from("ui.formatPoints.open")),
        _ => {}
    }

    for id in cmd::registry().specs().map(|s| s.id).chain(UI_COMMANDS.iter().map(|s| s.id)) {
        if let Some(tip) = command_tooltip(app, id)
            && ((!tip.menu_path.is_empty() && normalize_menu_path_str(tip.menu_path) == norm_full)
                || normalize_menu_token(tip.localized_label) == norm_full
                || normalize_menu_token(tip.label) == norm_full)
        {
            return Some(id.to_owned());
        }
    }
    None
}

/// Finalize a `ui.screenshot` response payload while enforcing `max_line_bytes` (`AUD-13-12`).
///
/// - When the response with inline `data_base64` fits within `max_line_bytes`: writes `validated_path`
///   (if provided) via `write_file` and returns a single `data_base64` field (never duplicating
///   `png_base64`).
/// - When the inline response exceeds `max_line_bytes` and `validated_path` is `Some(dest)`: checks
///   that path-only metadata fits within `max_line_bytes` before writing, writes `dest` atomically
///   via `write_file`, and returns path-only metadata without `data_base64` (`"data_base64_omitted": true`,
///   `"omitted_reason"`).
/// - When the inline response exceeds `max_line_bytes` and `validated_path` is `None`: fails with
///   `ErrorCode::ResourceLimit` and performs zero disk writes.
pub fn finalize_screenshot_payload_with_limit<F>(
    region_raw: &str,
    target: RenderTargetSpec,
    png: &[u8],
    validated_path: Option<&str>,
    max_line_bytes: usize,
    write_file: F,
) -> Result<Value, EngineError>
where
    F: FnOnce(&str, &[u8]) -> Result<(), EngineError>,
{
    super::super::control_bridge::finalize_screenshot_payload_with_contract(
        region_raw,
        target.width_px,
        target.height_px,
        target.dpi,
        png,
        validated_path,
        max_line_bytes,
        super::super::control_bridge::ScreenshotWireContract::OffscreenFixedHeadroom {
            headroom_bytes: super::super::control_bridge::OFFSCREEN_SCREENSHOT_ENVELOPE_HEADROOM_BYTES,
        },
        write_file,
    )
}

fn dispatch_gui_screenshot(app: &mut UiApp, params: &Value) -> Result<Value, EngineError> {
    let region_raw = opt_non_empty_str_param(params, &["region", "target"]).map_err(bad_input_err)?.unwrap_or("full_window");
    let region = match region_raw.to_ascii_lowercase().as_str() {
        "full_window" | "full" | "window" | "workspace" | "viewport" => ScreenshotRegionTarget::FullWindow,
        "canvas" => ScreenshotRegionTarget::Canvas,
        "dialog" => ScreenshotRegionTarget::Dialog,
        other => return Err(bad_input_err(format!("unsupported screenshot region `{other}`"))),
    };
    let width_px = parse_bounded_u32(params.get("width_px"), 1280, 64, 4096, "width_px").map_err(bad_input_err)?;
    let height_px = parse_bounded_u32(params.get("height_px"), 800, 64, 4096, "height_px").map_err(bad_input_err)?;
    let dpi = if params.get("dpi").is_some_and(|v| !v.is_null()) {
        parse_bounded_u32(params.get("dpi"), 144, 72, 600, "dpi").map_err(bad_input_err)?
    } else if let Some(sf) = opt_finite_f64_param(params, &["scale_factor"]).map_err(bad_input_err)? {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let computed = (96.0 * sf.clamp_or_lo(0.5, 6.0)).round() as u32;
        computed.clamp_or_lo(72, 600)
    } else {
        144
    };
    let dpi_u16 = u16::try_from(dpi).unwrap_or(144);
    let path_arg = opt_non_empty_str_param(params, &["path"]).map_err(bad_input_err)?;
    let validated_path = if let Some(raw_path) = path_arg { Some(app.session().validate_host_write_path(raw_path)?) } else { None };

    let target = RenderTargetSpec { width_px, height_px, dpi: dpi_u16 };
    let img = app.render_egui_shell_rgba(target, region).map_err(|err| {
        let msg = err.to_string();
        if msg.contains("no modal dialog") || msg.contains("unavailable") {
            EngineError::with_code(ErrorCode::Conflict, msg)
        } else {
            EngineError::with_code(ErrorCode::BadInput, msg)
        }
    })?;
    let png = encode_png(&img).map_err(|e| EngineError::with_code(ErrorCode::InternalError, e.to_string()))?;
    let actual_target = RenderTargetSpec { width_px: img.width_px, height_px: img.height_px, dpi: img.dpi };
    finalize_screenshot_payload_with_limit(
        region_raw,
        actual_target,
        &png,
        validated_path.as_deref(),
        crate::control_io::MAX_CONTROL_LINE_BYTES,
        |dest_path, bytes| app.session().write_host_file_atomic(dest_path, bytes),
    )
}

fn human_path_only_err(message: impl Into<String>) -> EngineError {
    EngineError::with_code(ErrorCode::Conflict, message).with_details(json!({ "code": "human_path_only_policy" }))
}

fn dispatch_gui_invoke_menu(app: &mut UiApp, params: &Value) -> Result<Value, EngineError> {
    let explicit_cmd = opt_non_empty_str_param(params, &["command_id", "command"]).map_err(bad_input_err)?;
    let menu_path = extract_menu_path_param(params)?;
    let explicit_params = params.get("params").filter(|v| match v {
        Value::Null => false,
        Value::Object(map) => !map.is_empty(),
        _ => true,
    });
    if app.is_human_path_only() && explicit_params.is_some() {
        return Err(human_path_only_err("direct command parameter injection via `ui.invoke_menu(params)` is blocked in human-path-only mode"));
    }
    let resolved_cmd: String = if let Some(cmd) = explicit_cmd {
        cmd.to_owned()
    } else if let Some((raw_path, segs)) = menu_path {
        resolve_menu_command_by_path(app, &raw_path, &segs)
            .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("menu path `{raw_path}` not found")))?
    } else {
        return Err(bad_input_err("`ui.invoke_menu` requires non-empty `command_id` or `path`"));
    };
    let command_id = resolved_cmd.as_str();
    let cmd_params = match explicit_params {
        Some(v) => v.clone(),
        None => contextual_command_params(app, command_id),
    };
    if HybridCoexistenceArbiter::evaluate(app, false).modal_backdrop_active {
        return Err(EngineError::with_code(ErrorCode::Conflict, format!("cannot invoke menu command `{command_id}` while a modal dialog is open")));
    }
    let is_sort_ui_cmd = matches!(command_id, "ui.table.sortRowsAsc" | "ui.table.sortRowsDesc" | "ui.table.sortByRowTitles");
    let sort_has_explicit_scope =
        (is_sort_ui_cmd || command_id == "table.sortRows") && crate::control_io::host_routing::sort_rows_has_explicit_scope(explicit_params);
    if !sort_has_explicit_scope
        && let Some(tip) = command_tooltip(app, command_id)
        && !tip.enabled
    {
        return Err(EngineError::with_code(ErrorCode::Conflict, format!("menu command `{command_id}` is currently disabled")));
    }

    let (is_ui, result, mutated) = if is_sort_ui_cmd {
        if !sort_has_explicit_scope && let Some(reason) = crate::menus::tooltips::sort_rows_disabled_reason(app.session.document()) {
            return Err(EngineError::with_code(ErrorCode::Conflict, reason));
        }
        let sort_params = crate::control_io::host_routing::build_sort_rows_params(app, command_id, explicit_params);
        let out = app.execute_session_ui_cmd("table.sortRows", sort_params)?;
        (false, out.payload, out.mutated)
    } else if command_id == "sheet.delete" && explicit_params.is_none() {
        let sheet_id = app.session.document().active_sheet_id.clone().ok_or_else(|| bad_input_err("no active sheet available for `sheet.delete`"))?;
        let mut intents = PendingUiIntents::new();
        intents.push(UiIntent::RequestDeleteSheet { sheet_id });
        let outcomes = intents.commit_if_settled(app, false)?;
        match outcomes.into_iter().next() {
            Some(crate::egui_shell::UiIntentOutcome::Engine { outcome, .. }) => (false, outcome.payload, outcome.mutated),
            _ => (false, json!({ "confirm_open": app.egui_views.leading_dock.delete_confirm.is_some() }), false),
        }
    } else {
        match dispatch_ui_command_as_ui(app, command_id, &cmd_params)? {
            Some(res) => (true, res, false),
            None => {
                if command_id == "table.paste" && explicit_params.is_none() {
                    let target_sheet_id = crate::control_io::host_routing::resolve_data_sheet_id(app.document());
                    let mut intents = PendingUiIntents::new();
                    intents.push(UiIntent::OpenImportWizard { origin: crate::ImportOriginKind::Clipboard, is_live_link: false, target_sheet_id });
                    let _ = intents.commit_if_settled(app, false)?;
                    (true, json!({ "dialog": "import_paste_special", "opened": true }), false)
                } else if command_id == "table.pasteTranspose" && explicit_params.is_none() {
                    let mut intents = PendingUiIntents::new();
                    intents.push(UiIntent::GridPasteTransposeFromClipboard { start_coord: None });
                    let outcomes = intents.commit_if_settled(app, false)?;
                    match outcomes.into_iter().next() {
                        Some(crate::egui_shell::UiIntentOutcome::Engine { outcome, .. }) => (false, outcome.payload, outcome.mutated),
                        _ => (false, json!({}), false),
                    }
                } else if cmd::registry().get(command_id).is_some() {
                    let out = app.execute_session_ui_cmd(command_id, cmd_params)?;
                    (false, out.payload, out.mutated)
                } else {
                    return Err(EngineError::with_code(ErrorCode::NotFound, format!("unknown menu command `{command_id}`")));
                }
            }
        }
    };
    let _ = step_headless_batches(app, ViewportMetrics::default(), Vec::new())?;
    let mut response = json!({
        "invoked": true,
        "command_id": command_id,
        "ui": is_ui,
        "payload": result,
        "result": result,
    });
    if let Some(obj) = response.as_object_mut() {
        if is_ui {
            obj.insert(String::from("active_dialog"), json!(format!("{:?}", app.canvas_dialogs.active_dialog)));
        } else {
            obj.insert(String::from("mutated"), json!(mutated));
        }
    }
    Ok(response)
}

/// Schedule a scroll-into-view state adjustment on `app` for an offscreen Navigator sheet or
/// grid cell widget (`wid`), returning `true` when scroll state was modified.
pub fn ensure_widget_scrolled_into_view_state(app: &mut UiApp, metrics: ViewportMetrics, wid: &str) -> bool {
    if let Some(sheet_str) = wid.strip_prefix("nav.sheet.") {
        let sid = curvebook_doc::SheetId::from(sheet_str);
        if app.nav.folders.iter().any(|f| f.entries.iter().any(|e| e.sheet_id == sid)) {
            app.nav.navigator_open = true;
            for folder in &mut app.nav.folders {
                if folder.entries.iter().any(|e| e.sheet_id == sid) {
                    folder.collapsed = false;
                }
            }
            app.egui_views.leading_dock.nested_collapsed_parents.clear();
            app.egui_views.leading_dock.scroll_to_sheet = Some(sid);
            return true;
        }
    }
    let active_ds = app.document().active_sheet_id.as_ref().and_then(|id| app.document().data_sheet(id)).cloned();
    if let Some(ds) = active_ds {
        let mut grid_state = std::mem::take(&mut app.egui_views.column_grid);
        let layout_metrics = Tokens::from_theme_spec(&app.theme, &app.locale).metrics;
        #[allow(clippy::cast_possible_truncation)]
        let vp_w = metrics.logical_width as f32;
        #[allow(clippy::cast_possible_truncation)]
        let vp_h = metrics.logical_height as f32;
        let target = if let Some(coord) = parse_grid_cell_widget_id(wid) {
            Some(super::super::data_grid::ScrollCellTarget { is_x: false, row: coord.row, col: coord.col, subcol: coord.subcol })
        } else if let Some(col) = wid.strip_prefix("grid.col_title.").and_then(|s| s.parse::<usize>().ok()) {
            Some(super::super::data_grid::ScrollCellTarget { is_x: false, row: 0, col, subcol: 0 })
        } else {
            parse_x_cell_widget_id(wid)
                .or_else(|| wid.strip_prefix("grid.x.").and_then(|rest| parse_x_cell_widget_id(&format!("grid.xcell.{rest}"))))
                .map(|(row, subcol)| super::super::data_grid::ScrollCellTarget { is_x: true, row, col: 0, subcol })
        };
        let scrolled =
            target.is_some_and(|t| super::super::data_grid::scroll_cell_into_view(app, &ds, &mut grid_state, layout_metrics, (vp_w, vp_h), t));
        app.egui_views.column_grid = grid_state;
        return scrolled;
    }
    false
}

fn ensure_widget_scrolled_into_view(app: &mut UiApp, metrics: ViewportMetrics, wid: &str, meta: &mut FrameInspectMeta) -> Result<(), EngineError> {
    if resolve_widget_rect_in_meta(meta, wid).is_some() {
        return Ok(());
    }
    if ensure_widget_scrolled_into_view_state(app, metrics, wid) {
        let (m2, _, _) = step_headless_batches(app, metrics, Vec::new())?;
        *meta = m2;
    }
    Ok(())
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
/// Returns [`EngineError`] on invalid actions, buttons, coordinates, or target ambiguity.
pub fn parse_pointer_gesture_params(params: &Value, default_scroll_dy: f64) -> Result<ParsedPointerGestureParams<'_>, EngineError> {
    require_params_object_or_null(params, "ui.pointer_gesture").map_err(bad_input_err)?;
    let kind = opt_non_empty_str_param(params, &["kind", "action", "gesture"]).map_err(bad_input_err)?.unwrap_or("click").to_ascii_lowercase();
    if !matches!(kind.as_str(), "click" | "double_click" | "right_click" | "hover" | "move" | "scroll" | "wheel" | "drag" | "pinch") {
        return Err(bad_input_err(format!("unsupported pointer gesture kind `{kind}`")));
    }
    let button_str = opt_non_empty_str_param(params, &["button"]).map_err(bad_input_err)?.unwrap_or("primary");
    let button = parse_pointer_button_str(button_str)?;
    let key_mods = parse_modifiers_from_params(params)?;
    let egui_mods = to_egui_modifiers(key_mods);
    let metrics = parse_viewport_metrics_from_params(params)?;
    let widget_id = opt_non_empty_str_param(params, &["widget_id", "target_id"]).map_err(bad_input_err)?;
    let to_widget_id = opt_non_empty_str_param(params, &["to_widget_id", "end_widget_id"]).map_err(bad_input_err)?;
    let ensure_f32_coord = |v: f64, name: &str| -> Result<f64, EngineError> {
        if !v.is_finite() || v.abs() > f64::from(f32::MAX) {
            return Err(bad_input_err(format!("`{name}` ({v}) exceeds finite f32 coordinate range")));
        }
        Ok(v)
    };
    let explicit_x = opt_finite_f64_param(params, &["x"]).map_err(bad_input_err)?.map(|v| ensure_f32_coord(v, "x")).transpose()?;
    let explicit_y = opt_finite_f64_param(params, &["y"]).map_err(bad_input_err)?.map(|v| ensure_f32_coord(v, "y")).transpose()?;
    if explicit_x.is_some() != explicit_y.is_some() {
        return Err(bad_input_err("both `x` and `y` coordinates are required when targeting by coordinates"));
    }
    if widget_id.is_some() && explicit_x.is_some() {
        return Err(bad_input_err("ambiguous pointer gesture target: specify either `widget_id` or `x`/`y` coordinates, not both"));
    }
    if widget_id.is_none() && explicit_x.is_none() {
        return Err(bad_input_err("ui.pointer_gesture requires either `widget_id` or finite `x`/`y` coordinates"));
    }
    let dx = ensure_f32_coord(opt_finite_f64_param(params, &["delta_x"]).map_err(bad_input_err)?.unwrap_or(0.0), "delta_x")?;
    let dy = ensure_f32_coord(
        opt_finite_f64_param(params, &["delta_y"]).map_err(bad_input_err)?.unwrap_or(if params.get("delta_x").is_none() {
            default_scroll_dy
        } else {
            0.0
        }),
        "delta_y",
    )?;
    let scale_delta = opt_finite_f64_param(params, &["scale_delta"]).map_err(bad_input_err)?.unwrap_or(1.0);
    if kind == "pinch" && (!scale_delta.is_finite() || scale_delta <= 0.0) {
        return Err(bad_input_err("`scale_delta` must be a positive finite number"));
    }
    let end_x = opt_finite_f64_param(params, &["to_x", "end_x"]).map_err(bad_input_err)?.map(|v| ensure_f32_coord(v, "to_x")).transpose()?;
    let end_y = opt_finite_f64_param(params, &["to_y", "end_y"]).map_err(bad_input_err)?.map(|v| ensure_f32_coord(v, "to_y")).transpose()?;
    if end_x.is_some() != end_y.is_some() {
        return Err(bad_input_err("both `to_x`/`end_x` and `to_y`/`end_y` must be provided together for `drag`"));
    }
    let to_xy = end_x.zip(end_y);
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

/// Build synthetic `egui::Event` batches for a validated `ui.pointer_gesture`.
#[must_use]
pub fn build_pointer_gesture_batches(parsed: &ParsedPointerGestureParams<'_>, start_pos: Pos2, end_pos: Option<Pos2>) -> Vec<Vec<egui::Event>> {
    let button = parsed.button;
    let egui_mods = parsed.egui_mods;
    match parsed.kind.as_str() {
        "click" => click_pos_batches(start_pos, button, egui_mods),
        "right_click" => click_pos_batches(start_pos, egui::PointerButton::Secondary, egui_mods),
        "double_click" => vec![
            vec![egui::Event::PointerMoved(start_pos)],
            vec![egui::Event::PointerButton { pos: start_pos, button, pressed: true, modifiers: egui_mods }],
            vec![egui::Event::PointerButton { pos: start_pos, button, pressed: false, modifiers: egui_mods }],
            vec![egui::Event::PointerButton { pos: start_pos, button, pressed: true, modifiers: egui_mods }],
            vec![egui::Event::PointerButton { pos: start_pos, button, pressed: false, modifiers: egui_mods }],
        ],
        "move" | "hover" => vec![vec![egui::Event::PointerMoved(start_pos)]],
        "wheel" | "scroll" => {
            #[allow(clippy::cast_possible_truncation)]
            let delta = Vec2::new(parsed.delta_xy.0 as f32, parsed.delta_xy.1 as f32);
            vec![
                vec![egui::Event::PointerMoved(start_pos)],
                vec![egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta,
                    modifiers: egui_mods,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                }],
            ]
        }
        "pinch" => {
            #[allow(clippy::cast_possible_truncation)]
            let zoom_f32 = parsed.scale_delta.clamp_or_lo(0.1, 10.0) as f32;
            vec![vec![egui::Event::PointerMoved(start_pos)], vec![egui::Event::Zoom(zoom_f32)]]
        }
        "drag" => {
            let end = end_pos.unwrap_or(start_pos);
            drag_pos_batches(start_pos, end, button, egui_mods)
        }
        _ => Vec::new(),
    }
}

/// Clear `interaction.context_menu_target` after a coordinate `right_click` if no egui context menu opened.
pub fn clear_right_click_miss_context_menu(app: &mut UiApp) {
    if app.egui_views.column_grid.context_menu.is_none() && app.egui_views.leading_dock.context_menu.is_none() {
        app.interaction.context_menu_target = None;
    }
}

/// Return whether `wid` addresses the already-selected active grid cell without an open inline editor.
#[must_use]
pub fn is_grid_cell_widget_selected_without_inline_edit(app: &UiApp, wid: &str) -> bool {
    let active_for_sheet = app.document().active_sheet_id.as_ref().and_then(|sid| app.grid.active_cell_for_sheet(sid));
    crate::grid_view::parse_grid_cell_widget_id(wid).is_some_and(|coord| active_for_sheet == Some(coord))
        && app.egui_views.column_grid.inline_edit.is_none()
}

/// Commit any active grid inline editor cleanly before switching sheets or tabs.
pub fn commit_active_grid_inline_edit(app: &mut UiApp) {
    let _ = crate::interaction::commit_inline_edit_if_active(app);
}

fn collect_outcome_command_ids(outcomes: &[UiIntentOutcome]) -> Vec<String> {
    outcomes
        .iter()
        .filter_map(|o| match o {
            UiIntentOutcome::Engine { command_id, .. } | UiIntentOutcome::Ui { command_id, .. } => Some(command_id.clone()),
            UiIntentOutcome::ShellUpdated => None,
        })
        .collect()
}

fn merge_outcome_payloads(out: &mut Value, outcomes: &[UiIntentOutcome], skip_keys: &[&str], track_mutated: bool) {
    let Some(out_obj) = out.as_object_mut() else {
        return;
    };
    for o in outcomes {
        let val_opt = match o {
            UiIntentOutcome::Engine { outcome, .. } => {
                if track_mutated && outcome.mutated {
                    out_obj.insert(String::from("mutated"), json!(true));
                }
                Some(&outcome.payload)
            }
            UiIntentOutcome::Ui { result: Some(val), .. } => Some(val),
            UiIntentOutcome::Ui { result: None, .. } | UiIntentOutcome::ShellUpdated => None,
        };
        if let Some(map) = val_opt.and_then(Value::as_object) {
            for (k, v) in map {
                if !skip_keys.contains(&k.as_str()) {
                    out_obj.insert(k.clone(), v.clone());
                }
            }
        }
    }
}

/// Format the JSON response payload for `ui.pointer_gesture` from committed intent outcomes.
#[must_use]
pub fn format_pointer_gesture_result(kind: &str, widget_id: Option<&str>, start_pos: Pos2, outcomes: &[UiIntentOutcome]) -> Value {
    let mut out = json!({
        "handled": true,
        "kind": kind,
        "action": kind,
        "widget_id": widget_id,
        "x": f64::from(start_pos.x),
        "y": f64::from(start_pos.y),
        "commands": collect_outcome_command_ids(outcomes),
        "mutated": false,
    });
    merge_outcome_payloads(&mut out, outcomes, &["handled", "kind", "action", "widget_id", "x", "y", "commands"], true);
    out
}

/// Resolved pointer target and readout for `power.curve_hover`.
#[derive(Debug, Clone, Copy)]
pub struct PowerCurveHoverTarget {
    pub pos: Pos2,
    pub fraction_x: f64,
    pub hovered_pair: Option<(f64, f64)>,
}

/// Compute `power.curve_hover` fraction, pointer coordinates, and `(n, power)` readout.
///
/// # Errors
/// Returns [`EngineError`] if `power.curve_hover` is absent or `hover_fraction_x` is invalid.
pub fn resolve_power_curve_hover_target(app: &mut UiApp, meta: &FrameInspectMeta, params: &Value) -> Result<PowerCurveHoverTarget, EngineError> {
    let entry = meta
        .find_by_widget_id("power.curve_hover")
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, "widget `power.curve_hover` not found in current UI tree"))?;
    let explicit_frac = opt_finite_f64_param(params, &["hover_fraction_x", "fraction_x"]).map_err(bad_input_err)?;
    let hover_n_opt = opt_finite_f64_param(params, &["hover_n"]).map_err(bad_input_err)?;
    let frac = explicit_frac
        .map(|f| f.clamp_or_lo(0.0, 1.0))
        .or_else(|| {
            hover_n_opt.and_then(|n| {
                let pts = &app.canvas_dialogs.power_wizard.result.as_ref()?.power_curve;
                let min_n = pts.first().map_or(2.0, |p| p.n);
                let max_n = pts.last().map_or(min_n + 1.0, |p| p.n).max(min_n + 1.0);
                Some(((n - min_n) / (max_n - min_n)).clamp_or_lo(0.0, 1.0))
            })
        })
        .unwrap_or(0.5);
    #[allow(clippy::cast_possible_truncation)]
    let hover_x = entry.clipped_rect.left() + entry.clipped_rect.width() * (frac as f32);
    let hover_pos = Pos2::new(hover_x, entry.clipped_rect.center().y);
    let hovered_pair = app.canvas_dialogs.power_wizard.hover_at_fraction(frac);
    Ok(PowerCurveHoverTarget { pos: hover_pos, fraction_x: frac, hovered_pair })
}

fn dispatch_gui_pointer_gesture(app: &mut UiApp, params: &Value) -> Result<Value, EngineError> {
    let parsed = parse_pointer_gesture_params(params, 0.0)?;
    if app.is_human_path_only() && (parsed.widget_id.is_some() || parsed.to_widget_id.is_some()) {
        return Err(human_path_only_err("direct `ui.pointer_gesture(widget_id)` is blocked in human-path-only mode"));
    }

    if parsed.kind == "click" {
        let (_, _, _, _, t) = acquire_headless_egui_ctx(app, parsed.metrics);
        store_headless_egui_time(app, t + 0.5);
    }

    let (mut meta, _ak, _) = step_headless_batches(app, parsed.metrics, Vec::new())?;

    if let Some(wid) = parsed.widget_id
        && parsed.explicit_xy.is_none()
    {
        ensure_widget_scrolled_into_view(app, parsed.metrics, wid, &mut meta)?;
        if let Some(col_str) = wid.strip_prefix("formula_bar.open_col.")
            && let Ok(col) = col_str.parse::<usize>()
        {
            if !matches!(parsed.kind.as_str(), "click" | "double_click") {
                return Ok(json!({
                    "handled": true,
                    "kind": parsed.kind,
                    "action": parsed.kind,
                    "widget_id": wid,
                    "formula_bar_active": app.grid.formula_bar.active,
                }));
            }
            if HybridCoexistenceArbiter::evaluate(app, false).modal_backdrop_active {
                return Err(EngineError::with_code(ErrorCode::Conflict, format!("cannot open formula bar `{wid}` while a modal dialog is active")));
            }
            let badge_wid = format!("mv_formula.role_badge.{col}");
            if let Ok((pos, enabled, reason)) = resolve_widget_center_pt(app, &meta, parsed.metrics, &badge_wid) {
                if !enabled {
                    return Err(EngineError::with_code(ErrorCode::Conflict, reason.unwrap_or_else(|| format!("widget `{wid}` is disabled"))));
                }
                let _ = step_headless_batches(app, parsed.metrics, click_pos_batches(pos, egui::PointerButton::Primary, parsed.egui_mods))?;
            }
            if !app.grid.formula_bar.active {
                let _ = dispatch_ui_command_as_ui(app, "ui.table.openFormulaBar", &json!({ "col": col }))?;
                let _ = step_headless_batches(app, parsed.metrics, Vec::new())?;
            }
            return Ok(json!({
                "handled": true,
                "kind": parsed.kind,
                "action": parsed.kind,
                "widget_id": wid,
                "formula_bar_active": app.grid.formula_bar.active,
            }));
        }

        if wid == "power.curve_hover" {
            let hover = resolve_power_curve_hover_target(app, &meta, params)?;
            let _ = step_headless_batches(app, parsed.metrics, vec![vec![egui::Event::PointerMoved(hover.pos)]])?;
            app.interaction.last_logical_pos = Some([f64::from(hover.pos.x), f64::from(hover.pos.y)]);
            return Ok(json!({
                "handled": true,
                "kind": parsed.kind,
                "action": parsed.kind,
                "widget_id": wid,
                "x": f64::from(hover.pos.x),
                "y": f64::from(hover.pos.y),
                "hover_fraction_x": hover.fraction_x,
                "hover_n": hover.hovered_pair.map(|(n, _)| n),
                "hover_power": hover.hovered_pair.map(|(_, p)| p),
            }));
        }
    }

    let start_pos = match (parsed.explicit_xy, parsed.widget_id) {
        (Some((x, y)), _) =>
        {
            #[allow(clippy::cast_possible_truncation)]
            Pos2::new(x as f32, y as f32)
        }
        (None, Some(wid)) => {
            let (center, enabled, reason) = resolve_widget_center_pt(app, &meta, parsed.metrics, wid)?;
            if !enabled && !matches!(parsed.kind.as_str(), "hover" | "move") {
                return Err(EngineError::with_code(ErrorCode::Conflict, reason.unwrap_or_else(|| format!("widget `{wid}` is disabled"))));
            }
            center
        }
        _ => return Err(bad_input_err("`ui.pointer_gesture` requires `widget_id` or numeric `x` and `y`")),
    };

    let end_pos = if parsed.kind == "drag" {
        let ep = if let Some((tx, ty)) = parsed.to_xy {
            #[allow(clippy::cast_possible_truncation)]
            Pos2::new(tx as f32, ty as f32)
        } else if let Some(to_wid) = parsed.to_widget_id {
            let (center, _, _) = resolve_widget_center_pt(app, &meta, parsed.metrics, to_wid)?;
            center
        } else {
            return Err(bad_input_err("`drag` gesture requires `to_x`/`to_y` (or `end_x`/`end_y`) or `to_widget_id`"));
        };
        app.interaction.last_logical_pos = Some([f64::from(ep.x), f64::from(ep.y)]);
        Some(ep)
    } else {
        app.interaction.last_logical_pos = Some([f64::from(start_pos.x), f64::from(start_pos.y)]);
        None
    };

    let batches = build_pointer_gesture_batches(&parsed, start_pos, end_pos);
    let (_m2, _ak2, outcomes) = step_headless_batches(app, parsed.metrics, batches)?;
    if parsed.kind == "right_click" && parsed.widget_id.is_none() && !outcomes.iter().any(|o| !matches!(o, UiIntentOutcome::ShellUpdated)) {
        clear_right_click_miss_context_menu(app);
    }
    Ok(format_pointer_gesture_result(&parsed.kind, parsed.widget_id, start_pos, &outcomes))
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
/// Returns [`EngineError`] on invalid types or missing `text`.
pub fn parse_type_text_params(params: &Value) -> Result<ParsedTypeTextParams<'_>, EngineError> {
    require_params_object_or_null(params, "ui.type_text").map_err(bad_input_err)?;
    let text = opt_str_param(params, &["text"]).map_err(bad_input_err)?.ok_or_else(|| bad_input_err("`ui.type_text` requires string `text`"))?;
    let clear_param = opt_bool_param(params, &["clear_first", "clear_existing", "replace"]).map_err(bad_input_err)?;
    let submit = opt_bool_param(params, &["submit", "commit_enter", "press_enter"]).map_err(bad_input_err)?.unwrap_or(false);
    let widget_id = opt_non_empty_str_param(params, &["widget_id", "target_widget_id"]).map_err(bad_input_err)?;
    let metrics = parse_viewport_metrics_from_params(params)?;
    Ok(ParsedTypeTextParams { text, clear_param, submit, widget_id, metrics })
}

/// Validate read-only `LinkedDataRegion` constraints and classify grid typing targets.
///
/// # Errors
/// Returns [`EngineError`] with `ErrorCode::Conflict` if the targeted cell belongs to a read-only `LinkedDataRegion`.
pub fn prepare_grid_type_text_target(
    app: &mut UiApp,
    widget_id: Option<&str>,
    live_focus_wid: Option<&str>,
    modal_backdrop_active: bool,
    egui_wants_kb: bool,
) -> Result<(bool, bool), EngineError> {
    let resolved_grid_coord =
        widget_id.and_then(parse_grid_cell_widget_id).or_else(|| live_focus_wid.and_then(parse_grid_cell_widget_id)).or_else(|| {
            if widget_id.is_none() && !modal_backdrop_active && !app.grid.formula_bar.active && live_focus_wid.is_none_or(|f| f.starts_with("grid."))
            {
                app.document().active_sheet_id.as_ref().and_then(|sid| app.grid.active_cell_for_sheet(sid))
            } else {
                None
            }
        });
    if let Some(coord) = resolved_grid_coord
        && let Some(ds) = app.document().active_sheet_id.as_ref().and_then(|id| app.document().data_sheet(id))
        && let Some(reg) = crate::grid_view::linked_region_for_cell_subcol(ds, coord.row, coord.col, coord.subcol)
    {
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("cell ({}, {}, {}) belongs to read-only LinkedDataRegion `{}`", coord.row, coord.col, coord.subcol, reg.id),
        ));
    }

    let is_x_cell_target = widget_id.or(live_focus_wid).is_some_and(|w| parse_x_cell_widget_id(w).is_some());
    let is_y_cell_target = widget_id.or(live_focus_wid).is_some_and(|w| parse_grid_cell_widget_id(w).is_some())
        || (widget_id.is_none() && resolved_grid_coord.is_some() && !egui_wants_kb);

    if let Some(wid) = widget_id.or(live_focus_wid)
        && let Some((row, subcol)) = parse_x_cell_widget_id(wid)
        && let Some(sheet_id) = app
            .document()
            .active_sheet_id
            .as_ref()
            .and_then(|id| app.document().data_sheet(id))
            .filter(|ds| matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_)))
            .map(|ds| ds.id.clone())
        && app.egui_views.column_grid.inline_edit.is_none()
    {
        // Bind the X-cell selection to the active sheet so a selection left on another sheet
        // (split view) never keeps `active_x_cell` pointing at that sheet (`GAP-07-02`, `R0.36`).
        app.grid.select_x_cell_for_sheet(&sheet_id, row, subcol);
    }

    Ok((is_x_cell_target, is_y_cell_target))
}

const fn key_event(key: Key, pressed: bool, repeat: bool, modifiers: Modifiers) -> egui::Event {
    egui::Event::Key { key, physical_key: Some(key), pressed, repeat, modifiers }
}

fn key_tap_events(key: Key, modifiers: Modifiers) -> [egui::Event; 2] {
    [key_event(key, true, false, modifiers), key_event(key, false, false, modifiers)]
}

/// Build `egui::Event` batches for `ui.type_text`.
#[must_use]
pub fn build_type_text_batches(
    text: &str,
    clear_first: bool,
    submit: bool,
    is_x_cell_target: bool,
    is_y_cell_target: bool,
    inline_edit_open: bool,
) -> Vec<Vec<egui::Event>> {
    let is_grid_cell = is_x_cell_target || is_y_cell_target;
    let is_grid_tsv = is_grid_cell && (text.contains('\t') || text.contains('\n') || text.contains('\r'));
    if is_grid_tsv {
        return vec![vec![egui::Event::Paste(text.to_owned())]];
    }
    if is_grid_cell && text.is_empty() && (submit || clear_first) {
        return vec![key_tap_events(Key::Backspace, Modifiers::NONE).into()];
    }
    let mut batches = Vec::new();
    if clear_first && (!is_grid_cell || inline_edit_open) {
        let mut clear_batch = Vec::with_capacity(4);
        clear_batch.extend(key_tap_events(Key::A, Modifiers::COMMAND));
        clear_batch.extend(key_tap_events(Key::Backspace, Modifiers::NONE));
        batches.push(clear_batch);
    }
    if !text.is_empty() {
        batches.push(vec![egui::Event::Text(text.to_owned())]);
    }
    if !batches.is_empty() {
        // Settle pass opens and focuses freshly activated inline cell editors (`first_frame = false`)
        // so a subsequent `Enter` submit pass commits cleanly instead of being ignored on `first_frame`.
        batches.push(Vec::new());
    }
    if submit {
        batches.push(key_tap_events(Key::Enter, Modifiers::NONE).into());
    }
    batches
}

/// Format the JSON response payload for `ui.type_text`.
#[must_use]
pub fn format_type_text_result(app: &UiApp, text: &str, widget_id: Option<&str>, submit: bool, outcomes: &[UiIntentOutcome]) -> Value {
    let committed_cmd = outcomes.iter().rev().find_map(|o| match o {
        UiIntentOutcome::Engine { command_id, .. } | UiIntentOutcome::Ui { command_id, .. } => Some(command_id.clone()),
        UiIntentOutcome::ShellUpdated => None,
    });
    let mut out = json!({
        "typed": true,
        "text": text,
        "widget_id": widget_id,
        "submit": submit,
        "committed": committed_cmd.is_some(),
        "command_id": committed_cmd,
    });
    if (widget_id == Some("formula_bar.input") || app.grid.formula_bar.active)
        && let Some(obj) = out.as_object_mut()
    {
        obj.insert(String::from("is_valid"), json!(app.grid.formula_bar.is_valid));
        obj.insert(String::from("parse_error"), json!(app.grid.formula_bar.parse_error));
        obj.insert(String::from("formula_bar_active"), json!(app.grid.formula_bar.active));
    }
    out
}

fn dispatch_gui_type_text(app: &mut UiApp, params: &Value) -> Result<Value, EngineError> {
    let parsed = parse_type_text_params(params)?;
    if app.is_human_path_only()
        && let Some(wid) = parsed.widget_id
        && app.focus_widget_id.as_deref() != Some(wid)
    {
        return Err(human_path_only_err(format!("focus-jumping `ui.type_text(widget_id = {wid})` is blocked in human-path-only mode")));
    }

    if let Some(wid) = parsed.widget_id {
        if app.is_human_path_only() {
            let _ = ensure_egui_focus_if_needed(app, parsed.metrics)?;
        } else {
            if parse_grid_cell_widget_id(wid).is_some() || parse_x_cell_widget_id(wid).is_some() {
                // Exceed egui's double-click interval so focusing a previously clicked cell never opens inline_edit.
                let (_, _, _, _, t) = acquire_headless_egui_ctx(app, parsed.metrics);
                store_headless_egui_time(app, t + 0.5);
            }
            let _ = dispatch_gui_pointer_gesture(app, &json!({ "kind": "click", "widget_id": wid, "viewport": params.get("viewport") }))?;
        }
    } else {
        let _ = ensure_egui_focus_if_needed(app, parsed.metrics)?;
    }

    let modal_active = HybridCoexistenceArbiter::evaluate(app, false).modal_backdrop_active;
    let egui_wants_kb = app.headless_egui.inner.lock().ok().and_then(|g| g.as_ref().map(|(c, _)| c.egui_wants_keyboard_input())).unwrap_or(false);
    let focus_copy = app.focus_widget_id.clone();
    let (is_x_cell_target, is_y_cell_target) =
        prepare_grid_type_text_target(app, parsed.widget_id, focus_copy.as_deref(), modal_active, egui_wants_kb)?;
    let explicit_y_cell = parsed.widget_id.is_some_and(|w| parse_grid_cell_widget_id(w).is_some());
    if explicit_y_cell {
        let _ = step_headless_batches(app, parsed.metrics, Vec::new())?;
    }

    let clear_first = parsed.clear_param.unwrap_or_else(|| parsed.widget_id.is_some() && !(is_x_cell_target || is_y_cell_target));
    let inline_open = app.egui_views.column_grid.inline_edit.is_some();
    let batches = build_type_text_batches(parsed.text, clear_first, parsed.submit, is_x_cell_target, is_y_cell_target, inline_open);
    let (_, _, all_outcomes) =
        if batches.is_empty() { (FrameInspectMeta::default(), None, Vec::new()) } else { step_headless_batches(app, parsed.metrics, batches)? };
    Ok(format_type_text_result(app, parsed.text, parsed.widget_id, parsed.submit, &all_outcomes))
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
/// Returns [`EngineError`] on missing/unsupported key or invalid modifiers/viewport.
pub fn parse_press_key_params(params: &Value) -> Result<ParsedPressKeyParams<'_>, EngineError> {
    require_params_object_or_null(params, "ui.press_key").map_err(bad_input_err)?;
    let key_raw =
        opt_non_empty_str_param(params, &["key"]).map_err(bad_input_err)?.ok_or_else(|| bad_input_err("`ui.press_key` requires non-empty `key`"))?;
    let key = parse_egui_key(key_raw).ok_or_else(|| bad_input_err(format!("unsupported key `{key_raw}`")))?;
    let key_mods = parse_modifiers_from_params(params)?;
    let modifiers = to_egui_modifiers(key_mods);
    let repeat = opt_bool_param(params, &["repeat"]).map_err(bad_input_err)?.unwrap_or(false);
    let metrics = parse_viewport_metrics_from_params(params)?;
    Ok(ParsedPressKeyParams { key_raw, key, modifiers, repeat, metrics })
}

/// Build `egui::Event` batches for `ui.press_key`.
#[must_use]
pub fn build_press_key_batches(key: Key, modifiers: Modifiers, repeat: bool) -> Vec<Vec<egui::Event>> {
    let mut batches = vec![
        vec![egui::Event::ModifiersChanged(modifiers), key_event(key, true, repeat, modifiers)],
        vec![egui::Event::ModifiersChanged(modifiers), key_event(key, false, repeat, modifiers)],
    ];
    if !modifiers.is_none() {
        batches.push(vec![egui::Event::ModifiersChanged(Modifiers::NONE)]);
    }
    batches
}

/// Format the JSON response payload for `ui.press_key`.
#[must_use]
pub fn format_press_key_result(key_raw: &str, outcomes: &[UiIntentOutcome]) -> Value {
    let mut out = json!({
        "handled": true,
        "key": key_raw,
        "commands": collect_outcome_command_ids(outcomes),
    });
    merge_outcome_payloads(&mut out, outcomes, &["handled", "key", "commands"], false);
    out
}

fn dispatch_gui_press_key(app: &mut UiApp, params: &Value) -> Result<Value, EngineError> {
    let parsed = parse_press_key_params(params)?;
    let _ = ensure_egui_focus_if_needed(app, parsed.metrics)?;
    let batches = build_press_key_batches(parsed.key, parsed.modifiers, parsed.repeat);
    let (_, _, outcomes) = step_headless_batches(app, parsed.metrics, batches)?;
    Ok(format_press_key_result(parsed.key_raw, &outcomes))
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

const NUMERIC_TAB_INDICES: [&str; 64] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20", "21", "22", "23", "24", "25",
    "26", "27", "28", "29", "30", "31", "32", "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47", "48", "49",
    "50", "51", "52", "53", "54", "55", "56", "57", "58", "59", "60", "61", "62", "63",
];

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
                return Err(bad_input_err(format!("`{key}` must be a non-empty string or non-negative integer")));
            }
            return Ok(Some(trimmed));
        }
        if let Some(idx_u64) = val.as_u64() {
            let idx = usize::try_from(idx_u64).map_err(|_| bad_input_err(format!("`{key}` index out of range")))?;
            let static_str = NUMERIC_TAB_INDICES
                .get(idx)
                .copied()
                .ok_or_else(|| bad_input_err(format!("`{key}` index {idx} exceeds supported tab range (0..{})", NUMERIC_TAB_INDICES.len())))?;
            return Ok(Some(static_str));
        }
        return Err(bad_input_err(format!("`{key}` must be a non-empty string or non-negative integer")));
    }
    Ok(None)
}

/// Parse and validate `ui.switch_tab` request parameters.
///
/// # Errors
/// Returns [`EngineError`] if neither `sheet_id` nor `tab_id`/`tab` is present or metrics are invalid.
pub fn parse_switch_tab_params(params: &Value) -> Result<ParsedSwitchTabParams<'_>, EngineError> {
    require_params_object_or_null(params, "ui.switch_tab").map_err(bad_input_err)?;
    let metrics = parse_viewport_metrics_from_params(params)?;
    if let Some(sheet_id) = opt_non_empty_str_param(params, &["sheet_id"]).map_err(bad_input_err)? {
        return Ok(ParsedSwitchTabParams { target: ParsedSwitchTabTarget::Sheet(sheet_id), metrics });
    }
    let tab_id =
        parse_tab_target_str_or_index(params)?.ok_or_else(|| bad_input_err("`ui.switch_tab` requires non-empty `tab_id`, `tab`, or `sheet_id`"))?;
    Ok(ParsedSwitchTabParams { target: ParsedSwitchTabTarget::Tab(tab_id), metrics })
}

/// Find the rendered widget node in `meta` corresponding to a `ui.switch_tab` target.
#[must_use]
pub fn find_switch_tab_widget_in_meta<'a>(meta: &'a FrameInspectMeta, target: &ParsedSwitchTabTarget<'_>) -> Option<&'a FrameInspectNodeMeta> {
    match target {
        ParsedSwitchTabTarget::Sheet(sheet_id) => {
            let nav_wid = format!("nav.sheet.{sheet_id}");
            meta.find_by_widget_id(&nav_wid)
        }
        ParsedSwitchTabTarget::Tab(tab_id) => {
            let candidates = [(*tab_id).to_owned(), format!("result.tab.{tab_id}"), format!("edit.tab.{tab_id}")];
            candidates
                .iter()
                .find_map(|cand| meta.find_by_widget_id(cand))
                .or_else(|| {
                    meta.entries.iter().find(|e| {
                        entry_belongs_to_scope(e, "tabs") && (e.widget_id.ends_with(&format!(".{tab_id}")) || e.label.eq_ignore_ascii_case(tab_id))
                    })
                })
                .or_else(|| {
                    let idx = tab_id.parse::<usize>().ok()?;
                    meta.entries
                        .iter()
                        .filter(|e| e.role == "tab" && entry_belongs_to_scope(e, "tabs"))
                        .nth(idx)
                        .or_else(|| meta.entries.iter().filter(|e| entry_belongs_to_scope(e, "tabs")).nth(idx))
                })
        }
    }
}

const POWER_STAGE_ALIASES: &[(&[&str], usize)] = &[
    (&["0", "design", "experiment_design", "power.stage.1", "power.tab.design"], 0),
    (&["1", "effect", "effect_size", "power.stage.2", "power.tab.effect"], 1),
    (&["2", "alpha", "power", "alpha_power", "significance", "significance_and_solve", "power.stage.3", "power.tab.alpha"], 2),
    (&["3", "results", "sensitivity", "power.stage.4", "power.tab.results"], 3),
];

/// Execute `PowerAndSampleSize` stage switching directly on `app` when `tab_id` names a stage.
///
/// # Errors
/// Returns [`EngineError`] if advancing or stepping back fails.
pub fn try_switch_power_wizard_stage(app: &mut UiApp, tab_id: &str) -> Result<Option<Value>, EngineError> {
    if !matches!(app.canvas_dialogs.active_dialog, ActiveDialog::PowerAndSampleSize) {
        return Ok(None);
    }
    let norm = tab_id.trim().to_ascii_lowercase();
    let Some(target_idx) = POWER_STAGE_ALIASES.iter().find_map(|(aliases, idx)| aliases.contains(&norm.as_str()).then_some(*idx)) else {
        return Ok(None);
    };
    while app.canvas_dialogs.power_wizard.stage.index() < target_idx {
        let _ = crate::egui_shell::dialog_actions::execute_dialog_button_action(app, "next")?;
    }
    while app.canvas_dialogs.power_wizard.stage.index() > target_idx {
        let _ = crate::egui_shell::dialog_actions::execute_dialog_button_action(app, "back")?;
    }
    Ok(Some(json!({
        "switched": true,
        "tab_id": tab_id,
        "stage_index": app.canvas_dialogs.power_wizard.stage.index(),
        "stage": app.canvas_dialogs.power_wizard.stage.label(),
    })))
}

/// Switch to an off-screen `ResultSheet` tab or select a sheet by ID when not visible in `meta`.
///
/// # Errors
/// Returns [`EngineError`] with `ErrorCode::NotFound` if the sheet or tab does not exist.
pub fn execute_switch_tab_fallback(app: &mut UiApp, target: &ParsedSwitchTabTarget<'_>) -> Result<Value, EngineError> {
    match target {
        ParsedSwitchTabTarget::Sheet(sheet_id) => {
            let _ = app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": sheet_id }))?;
            let doc = app.document().clone();
            if let Some(active_id) = doc.active_sheet_id.clone() {
                app.split.sync_pin_invariants(&doc);
                app.canvas_dialogs.on_sheet_selected_with_auto_modal(&doc, &active_id, false);
            }
            Ok(json!({ "switched": true, "sheet_id": sheet_id, "widget_id": format!("nav.sheet.{sheet_id}") }))
        }
        ParsedSwitchTabTarget::Tab(tab_id) => {
            let active_rs_id = app.document().active_sheet_id.clone();
            if let Some(rs_id) = active_rs_id
                && let Some(rs) = app.document().result_sheet(&rs_id).cloned()
            {
                if rs.tabs.iter().any(|t| t.id == *tab_id || t.title.eq_ignore_ascii_case(tab_id)) {
                    if !app.canvas_dialogs.result_view.select_tab_by_id(&rs, tab_id)
                        && let Some(pos) = rs.tabs.iter().position(|t| t.title.eq_ignore_ascii_case(tab_id))
                    {
                        app.canvas_dialogs.result_view.active_tab_index = pos;
                    }
                    return Ok(json!({ "switched": true, "tab_id": tab_id, "widget_id": format!("result.tab.{tab_id}") }));
                }
                if let Ok(idx) = tab_id.parse::<usize>()
                    && idx < rs.tabs.len()
                {
                    app.canvas_dialogs.result_view.select_tab(idx, rs.tabs.len());
                    let resolved_id = rs.tabs[idx].id.clone();
                    return Ok(json!({
                        "switched": true,
                        "tab_id": resolved_id,
                        "tab_index": idx,
                        "widget_id": format!("result.tab.{resolved_id}"),
                    }));
                }
            }
            Err(EngineError::with_code(ErrorCode::NotFound, format!("tab `{tab_id}` not found in current UI tree")))
        }
    }
}

fn dispatch_gui_switch_tab(app: &mut UiApp, params: &Value) -> Result<Value, EngineError> {
    if app.is_human_path_only() {
        return Err(human_path_only_err("direct `ui.switch_tab` is blocked in human-path-only mode"));
    }
    let parsed = parse_switch_tab_params(params)?;
    if matches!(parsed.target, ParsedSwitchTabTarget::Sheet(_)) {
        commit_active_grid_inline_edit(app);
    }
    if let ParsedSwitchTabTarget::Tab(tab_id) = parsed.target
        && let Some(res) = try_switch_power_wizard_stage(app, tab_id)?
    {
        let _ = step_headless_batches(app, parsed.metrics, Vec::new())?;
        return Ok(res);
    }
    let (meta, _, _) = step_headless_batches(app, parsed.metrics, Vec::new())?;
    if let Some(entry) = find_switch_tab_widget_in_meta(&meta, &parsed.target) {
        if !entry.enabled {
            let tab_label = match parsed.target {
                ParsedSwitchTabTarget::Sheet(s) => s,
                ParsedSwitchTabTarget::Tab(t) => t,
            };
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                entry.disabled_reason.clone().unwrap_or_else(|| format!("tab `{tab_label}` is disabled")),
            ));
        }
        let pos = entry.clipped_rect.center();
        let wid = entry.widget_id.clone();
        let _ = step_headless_batches(app, parsed.metrics, click_pos_batches(pos, egui::PointerButton::Primary, Modifiers::NONE))?;
        return Ok(match parsed.target {
            ParsedSwitchTabTarget::Sheet(sheet_id) => json!({ "switched": true, "sheet_id": sheet_id, "widget_id": wid }),
            ParsedSwitchTabTarget::Tab(tab_id) => json!({ "switched": true, "tab_id": tab_id, "widget_id": wid }),
        });
    }
    let out = execute_switch_tab_fallback(app, &parsed.target)?;
    let _ = step_headless_batches(app, parsed.metrics, Vec::new())?;
    Ok(out)
}
