//! Result diagnostics/report commands, rich text annotation styling, and quick analysis dispatch.

use curvebook_doc::{ErrorCode, ProjectDocument, SheetId};
use curvebook_engine::EngineError;
use curvebook_text::edit::{StyleToggle, range_has_style, rich_len};
use serde_json::{Value, json};

use crate::UiApp;
use crate::control_io::ControlCallError;
use crate::control_io::params::{
    bad_input_pointer_err, has_non_null_key, opt_bool_param, opt_finite_f64_param, opt_non_empty_str_param, opt_usize_param, resolve_sheet_id_param,
    resolve_target_result_sheet_id,
};
use crate::dialogs_canvas::{ActiveInspector, AssumptionDiagnosticBanner, SplitWorkspaceState};
use crate::egui_shell::canvas_view::CanvasViewEguiState;
use crate::egui_shell::center_stage::SplitPaneSlot;
use crate::workspace_nav::ActiveWorkspacePane;

pub(super) fn dispatch_ui_result_copy_methods_report(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let rs_id = resolve_target_result_sheet_id(app.document(), params)?;
    if let Some(fmt) = opt_non_empty_str_param(params, &["format"])? {
        app.canvas_dialogs.result_view.report_format = fmt.to_owned();
    }
    if let Some(scope) = opt_non_empty_str_param(params, &["scope"])? {
        app.canvas_dialogs.result_view.report_scope = scope.to_owned();
    }
    let skip_os_clipboard = opt_bool_param(params, &["skip_os_clipboard"])? == Some(true);
    let intent = app.canvas_dialogs.result_view.generate_report_intent(&rs_id);
    let outcome = app.execute_command(&intent.command_id, intent.params)?;
    if let Some(canon_fmt) = outcome.payload.get("format").and_then(Value::as_str) {
        app.canvas_dialogs.result_view.report_format = canon_fmt.to_owned();
    }
    if let Some(canon_scope) = outcome.payload.get("scope").and_then(Value::as_str) {
        app.canvas_dialogs.result_view.report_scope = canon_scope.to_owned();
    }
    let report = outcome.payload.get("report").and_then(Value::as_str).unwrap_or_default().to_owned();
    app.canvas_dialogs.result_view.last_methods_report = Some(report.clone());

    let clipboard_status = if skip_os_clipboard {
        Value::Null
    } else {
        let status = app.write_clipboard_text(&report).map_err(|err| ControlCallError::from(format!("clipboard write failed: {err}")))?;
        serde_json::to_value(status).map_err(|err| ControlCallError::from(format!("failed to serialize clipboard status: {err}")))?
    };
    Ok(json!({
        "sheet_id": rs_id.as_str(),
        "format": app.canvas_dialogs.result_view.effective_report_format(),
        "scope": app.canvas_dialogs.result_view.effective_report_scope(),
        "report": report,
        "clipboard_status": clipboard_status,
    }))
}

pub(super) fn dispatch_ui_result_apply_remediation(app: &UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let _ = opt_non_empty_str_param(params, &["result_sheet_id"])?;
    let _ = resolve_sheet_id_param(params)?;
    let rs_id = resolve_target_result_sheet_id(app.document(), params).ok();
    Err(EngineError::with_code(
        ErrorCode::Conflict,
        "automatic assumption remediation is disabled under QOL-7 diagnostics-only policy (diagnostics_only_policy); zero document mutation performed",
    )
    .with_details(json!({
        "code": "diagnostics_only_policy",
        "policy": "QOL-7",
        "result_sheet_id": rs_id.as_ref().map(SheetId::as_str),
        "mutated": false,
    }))
    .with_remediation("Use `ui.result.inspectDiagnostics` to inspect Residuals/Diagnostics tabs or press Cmd+Shift+R to change test parameters explicitly.")
    .into())
}

pub(super) fn dispatch_ui_result_copy_ai_bundle(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let rs_id = resolve_target_result_sheet_id(app.document(), params)?;
    let skip_os_clipboard = opt_bool_param(params, &["skip_os_clipboard"])? == Some(true);
    let outcome = app.execute_command(
        "result.generateReport",
        json!({
            "result_sheet_id": rs_id.as_str(),
            "format": "markdown",
            "scope": "full",
            "include_audit": true,
        }),
    )?;
    let report = outcome.payload.get("report").and_then(Value::as_str).unwrap_or_default().to_owned();

    let clipboard_status = if skip_os_clipboard {
        Value::Null
    } else {
        let status = app.write_clipboard_text(&report).map_err(|err| ControlCallError::from(format!("clipboard write failed: {err}")))?;
        serde_json::to_value(status).map_err(|err| ControlCallError::from(format!("failed to serialize clipboard status: {err}")))?
    };
    let notice_msg = app.tr("notice.copied_ai_bundle").to_owned();
    app.canvas_dialogs.publish_notice(
        crate::dialogs_canvas::NoticeSeverity::Info,
        notice_msg,
        None,
        Some(crate::dialogs_canvas::NoticeKey::Operation(String::from("result.copy_ai_bundle"))),
    );
    Ok(json!({
        "sheet_id": rs_id.as_str(),
        "format": "markdown",
        "scope": "full",
        "include_audit": true,
        "report": report,
        "clipboard_status": clipboard_status,
    }))
}

pub(super) fn dispatch_ui_result_inspect_diagnostics(app: &mut UiApp, params: &Value, from_ui: bool) -> Result<Value, ControlCallError> {
    let requested_tab = opt_non_empty_str_param(params, &["tab_id"]).map_err(|m| bad_input_pointer_err("/tab_id", m))?;
    let requested_tab_index = opt_usize_param(params, &["tab_index"]).map_err(|m| bad_input_pointer_err("/tab_index", m))?;
    let preserve_tab_opt = opt_bool_param(params, &["preserve_tab"]).map_err(|m| bad_input_pointer_err("/preserve_tab", m))?;
    if requested_tab.is_some() && requested_tab_index.is_some() {
        return Err(bad_input_pointer_err("/tab_index", "ui.result.inspectDiagnostics cannot combine `tab_id` with `tab_index`").into());
    }
    if requested_tab.is_some() && preserve_tab_opt.is_some() {
        return Err(bad_input_pointer_err("/preserve_tab", "ui.result.inspectDiagnostics cannot combine `tab_id` with `preserve_tab`").into());
    }
    if requested_tab_index.is_some() && preserve_tab_opt.is_some() {
        return Err(bad_input_pointer_err("/preserve_tab", "ui.result.inspectDiagnostics cannot combine `tab_index` with `preserve_tab`").into());
    }
    let preserve_tab = preserve_tab_opt == Some(true);
    let (rs_id, detail_tab_ids, active_tab_id, banner) = {
        let doc = app.session.document();
        let rs_id = resolve_target_result_sheet_id(doc, params)?;
        let rs = doc.result_sheet(&rs_id).ok_or_else(|| format!("result sheet `{}` not found", rs_id.as_str()))?;
        app.shell.canvas_dialogs.result_view.sync_with_result(rs);
        let banner = AssumptionDiagnosticBanner::from_result(rs);
        let mut detail_tab_ids: Vec<String> = banner.as_ref().map(|b| b.detail_tab_ids.clone()).unwrap_or_else(|| {
            rs.tabs
                .iter()
                .filter(|t| {
                    matches!(
                        t.kind,
                        curvebook_doc::ResultTabKind::Diagnostics
                            | curvebook_doc::ResultTabKind::NormalQq
                            | curvebook_doc::ResultTabKind::Residuals
                            | curvebook_doc::ResultTabKind::CovarianceMatrix
                            | curvebook_doc::ResultTabKind::LogMinusLog
                    )
                })
                .map(|t| t.id.clone())
                .collect()
        });
        if detail_tab_ids.is_empty() {
            detail_tab_ids = rs.tabs.iter().map(|t| t.id.clone()).collect();
        }

        if let Some(tab_id) = requested_tab {
            if !app.shell.canvas_dialogs.result_view.select_tab_by_id(rs, tab_id) {
                return Err(format!("result sheet `{}` has no tab `{tab_id}`", rs_id.as_str()).into());
            }
        } else if let Some(idx) = requested_tab_index {
            if idx >= rs.tabs.len() {
                return Err(bad_input_pointer_err("/tab_index", format!("tab_index {idx} out of range (sheet has {} tabs)", rs.tabs.len())).into());
            }
            app.shell.canvas_dialogs.result_view.select_tab(idx, rs.tabs.len());
        } else if !preserve_tab && let Some(first_detail) = detail_tab_ids.first() {
            let _ = app.shell.canvas_dialogs.result_view.select_tab_by_id(rs, first_detail);
        }
        let active_tab_id = app.shell.canvas_dialogs.result_view.active_tab(rs).map(|t| t.id.clone());
        (rs_id, detail_tab_ids, active_tab_id, banner)
    };

    if from_ui {
        if app.document().active_sheet_id.as_ref() != Some(&rs_id) {
            if app.shell.split.enabled && app.shell.split.contains_sheet(&rs_id) {
                app.shell.split.inspector_pinned = true;
                app.shell.split.inspector_target_sheet_id = Some(rs_id.clone());
                app.shell.split.sync_pin_invariants(app.session.document());
            } else {
                let prev_active = app.document().active_sheet_id.clone();
                app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": rs_id.as_str() }))?;
                app.sync_split_after_sheet_select(prev_active.as_ref());
            }
        }
        app.nav.inspector_open = true;
        app.egui_views.trailing_collapsed_rail = false;
        app.egui_views.trailing_studio.results_tab = crate::egui_shell::trailing_studio::ResultsStudioTab::Assumptions;
        app.canvas_dialogs.active_inspector = ActiveInspector::ResultDetails;
        app.nav.active_pane = ActiveWorkspacePane::Inspector;
    }

    Ok(json!({
        "result_sheet_id": rs_id.as_str(),
        "active_tab_index": app.canvas_dialogs.result_view.active_tab_index,
        "tab_id": active_tab_id,
        "active_tab_id": active_tab_id,
        "detail_tab_ids": detail_tab_ids,
        "banner": banner,
        "inspector_open": app.nav.inspector_open && !app.egui_views.trailing_collapsed_rail,
        "mutated": false,
    }))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SelectedTextToolbarState {
    pub enabled: bool,
    pub align_enabled: bool,
    pub bold_active: bool,
    pub italic_active: bool,
    pub underline_active: bool,
}

#[derive(Clone)]
enum SelectedTextTarget {
    InlineSession { sheet_id: SheetId, secondary: bool },
    GraphTextBox { sheet_id: SheetId, ann_index: usize },
    LayoutCallout { sheet_id: SheetId, item_index: usize },
}

fn resolve_target_sheet_for_text(doc: &ProjectDocument, split: &SplitWorkspaceState, focused_secondary: bool, params: &Value) -> Option<SheetId> {
    if let Ok(Some(explicit)) = resolve_sheet_id_param(params) {
        return Some(explicit);
    }
    if split.enabled && focused_secondary {
        split.focused_pane_sheet(doc, true).or_else(|| doc.active_sheet_id.clone())
    } else {
        doc.active_sheet_id.clone()
    }
}

fn resolve_selected_text_target_with_views(
    doc: &ProjectDocument,
    split: &SplitWorkspaceState,
    primary_canvas: &CanvasViewEguiState,
    secondary_canvas: &CanvasViewEguiState,
    focused_secondary: bool,
    params: &Value,
) -> Option<SelectedTextTarget> {
    let sheet_id = resolve_target_sheet_for_text(doc, split, focused_secondary, params)?;
    let use_secondary = split.enabled && focused_secondary;
    let explicit_graph_idx = params.get("annotation_index").and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok());
    let explicit_layout_idx =
        params.get("item_index").or_else(|| params.get("panel_index")).and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok());

    if let Some(gs) = doc.graph_sheet(&sheet_id) {
        if explicit_graph_idx.is_none() {
            let candidates: [(&CanvasViewEguiState, bool); 2] =
                if use_secondary { [(secondary_canvas, true), (primary_canvas, false)] } else { [(primary_canvas, false), (secondary_canvas, true)] };
            for (view, is_sec) in candidates {
                if view.inline_text_session.as_ref().is_some_and(|s| s.target.sheet_id() == &sheet_id) {
                    return Some(SelectedTextTarget::InlineSession { sheet_id, secondary: is_sec });
                }
            }
        }
        let focused_view = if use_secondary { secondary_canvas } else { primary_canvas };
        let idx = explicit_graph_idx
            .or_else(|| focused_view.editing_textbox.as_ref().filter(|e| e.sheet_id == sheet_id).map(|e| e.annotation_index))
            .or_else(|| focused_view.selection_for_sheet(Some(&sheet_id)).1)
            .or_else(|| primary_canvas.editing_textbox.as_ref().filter(|e| e.sheet_id == sheet_id).map(|e| e.annotation_index))
            .or_else(|| primary_canvas.selection_for_sheet(Some(&sheet_id)).1)?;
        if matches!(gs.spec.annotations.get(idx), Some(curvebook_doc::GraphAnnotation::TextBox { .. })) {
            return Some(SelectedTextTarget::GraphTextBox { sheet_id, ann_index: idx });
        }
        return None;
    }
    if let Some(ls) = doc.layout_sheet(&sheet_id) {
        let focused_view = if use_secondary { secondary_canvas } else { primary_canvas };
        let idx = explicit_layout_idx
            .or_else(|| focused_view.editing_textbox.as_ref().filter(|e| e.sheet_id == sheet_id).map(|e| e.annotation_index))
            .or_else(|| focused_view.selection_for_sheet(Some(&sheet_id)).0)
            .or_else(|| primary_canvas.editing_textbox.as_ref().filter(|e| e.sheet_id == sheet_id).map(|e| e.annotation_index))
            .or_else(|| primary_canvas.selection_for_sheet(Some(&sheet_id)).0)?;
        if matches!(ls.spec.items.get(idx), Some(curvebook_doc::LayoutItem::TextCallout { .. })) {
            return Some(SelectedTextTarget::LayoutCallout { sheet_id, item_index: idx });
        }
    }
    None
}

fn resolve_selected_text_target(app: &UiApp, params: &Value) -> Option<SelectedTextTarget> {
    let focused_secondary = app.egui_views.center_stage.focused_split_pane == SplitPaneSlot::Secondary;
    resolve_selected_text_target_with_views(
        app.document(),
        &app.split,
        &app.egui_views.canvas_view,
        &app.egui_views.center_stage.secondary_canvas_view,
        focused_secondary,
        params,
    )
}

fn markdown_toggle_states(markdown: &str) -> (bool, bool, bool) {
    let (_, _, body) = curvebook_text::parse_text_box_directives(markdown);
    let rich = curvebook_text::parse_markup(body);
    let len = rich_len(&rich);
    if len == 0 {
        return (false, false, false);
    }
    (
        range_has_style(&rich, 0, len, StyleToggle::Bold),
        range_has_style(&rich, 0, len, StyleToggle::Italic),
        range_has_style(&rich, 0, len, StyleToggle::Underline),
    )
}

/// Inspect the active text selection/inline-edit target using live canvas views so the toolbar
/// and menus reflect live state even while `app.egui_views` is temporarily taken for rendering.
#[must_use]
pub(crate) fn selected_text_toolbar_state_with_views(
    doc: &ProjectDocument,
    split: &SplitWorkspaceState,
    primary_canvas: &CanvasViewEguiState,
    secondary_canvas: &CanvasViewEguiState,
    focused_secondary: bool,
) -> SelectedTextToolbarState {
    let Some(target) = resolve_selected_text_target_with_views(doc, split, primary_canvas, secondary_canvas, focused_secondary, &json!({})) else {
        return SelectedTextToolbarState::default();
    };
    match target {
        SelectedTextTarget::InlineSession { secondary, .. } => {
            let view = if secondary { secondary_canvas } else { primary_canvas };
            let Some(session) = view.inline_text_session.as_ref() else {
                return SelectedTextToolbarState::default();
            };
            let check = |toggle: StyleToggle| {
                if session.has_selection() || session.pending_style.is_some() {
                    session.has_style(toggle)
                } else {
                    let len = rich_len(&session.rich);
                    len > 0 && range_has_style(&session.rich, 0, len, toggle)
                }
            };
            SelectedTextToolbarState {
                enabled: true,
                align_enabled: session.supports_align(),
                bold_active: check(StyleToggle::Bold),
                italic_active: check(StyleToggle::Italic),
                underline_active: check(StyleToggle::Underline),
            }
        }
        SelectedTextTarget::GraphTextBox { sheet_id, ann_index } => {
            let md = doc
                .graph_sheet(&sheet_id)
                .and_then(|gs| gs.spec.annotations.get(ann_index))
                .and_then(|ann| match ann {
                    curvebook_doc::GraphAnnotation::TextBox { markdown, .. } => Some(markdown.as_str()),
                    _ => None,
                })
                .unwrap_or("");
            let (bold_active, italic_active, underline_active) = markdown_toggle_states(md);
            SelectedTextToolbarState { enabled: true, align_enabled: true, bold_active, italic_active, underline_active }
        }
        SelectedTextTarget::LayoutCallout { sheet_id, item_index } => {
            let md = doc
                .layout_sheet(&sheet_id)
                .and_then(|ls| ls.spec.items.get(item_index))
                .and_then(|item| match item {
                    curvebook_doc::LayoutItem::TextCallout { markdown, .. } => Some(markdown.as_str()),
                    _ => None,
                })
                .unwrap_or("");
            let (bold_active, italic_active, underline_active) = markdown_toggle_states(md);
            SelectedTextToolbarState { enabled: true, align_enabled: true, bold_active, italic_active, underline_active }
        }
    }
}

/// Return the live [`SelectedTextToolbarState`] from `app.egui_views`.
#[must_use]
pub(crate) fn selected_text_toolbar_state(app: &UiApp) -> SelectedTextToolbarState {
    let focused_secondary = app.egui_views.center_stage.focused_split_pane == SplitPaneSlot::Secondary;
    selected_text_toolbar_state_with_views(
        app.document(),
        &app.split,
        &app.egui_views.canvas_view,
        &app.egui_views.center_stage.secondary_canvas_view,
        focused_secondary,
    )
}

fn parse_hex_color_arg(raw: &str) -> Option<curvebook_palette::Rgba8> {
    let hex = raw.trim().strip_prefix('#')?;
    if !hex.is_ascii() {
        return None;
    }
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(hex.get(0..2)?, 16).ok()?;
            let g = u8::from_str_radix(hex.get(2..4)?, 16).ok()?;
            let b = u8::from_str_radix(hex.get(4..6)?, 16).ok()?;
            Some(curvebook_palette::Rgba8::rgb(r, g, b))
        }
        8 => {
            let r = u8::from_str_radix(hex.get(0..2)?, 16).ok()?;
            let g = u8::from_str_radix(hex.get(2..4)?, 16).ok()?;
            let b = u8::from_str_radix(hex.get(4..6)?, 16).ok()?;
            let a = u8::from_str_radix(hex.get(6..8)?, 16).ok()?;
            Some(curvebook_palette::Rgba8::rgba(r, g, b, a))
        }
        _ => None,
    }
}

fn build_text_style_patch(cmd_id: &str, params: &Value) -> Result<curvebook_text::TextBoxStylePatch, EngineError> {
    let mut patch = curvebook_text::TextBoxStylePatch::default();
    match cmd_id {
        "ui.text.setFont" => {
            if has_non_null_key(params, "font_family") && has_non_null_key(params, "font") {
                return Err(bad_input_pointer_err("/font", "ui.text.setFont cannot specify both `font_family` and `font`"));
            }
            let font = opt_non_empty_str_param(params, &["font_family", "font"])
                .map_err(|m| bad_input_pointer_err("/font_family", m))?
                .unwrap_or("ChartSans");
            patch.font_family = Some(font.to_owned());
        }
        "ui.text.setSize" => {
            let size_keys = ["font_size_pt", "size_pt", "size"];
            let present: Vec<&str> = size_keys.iter().copied().filter(|k| has_non_null_key(params, k)).collect();
            if present.len() > 1 {
                return Err(bad_input_pointer_err(
                    format!("/{}", present[1]),
                    format!("ui.text.setSize cannot combine `{}` with `{}`", present[0], present[1]),
                ));
            }
            let pt = opt_finite_f64_param(params, &size_keys).map_err(|m| bad_input_pointer_err("/font_size_pt", m))?.unwrap_or(10.0);
            if !(4.0..=96.0).contains(&pt) {
                return Err(bad_input_pointer_err("/font_size_pt", format!("`font_size_pt` ({pt}) must be within 4.0..=96.0")));
            }
            patch.font_size_pt = Some(pt);
        }
        "ui.text.larger" => patch.delta_size_pt = Some(2.0),
        "ui.text.smaller" => patch.delta_size_pt = Some(-2.0),
        "ui.text.toggleBold" => patch.toggle_bold = true,
        "ui.text.toggleItalic" => patch.toggle_italic = true,
        "ui.text.toggleUnderline" => patch.toggle_underline = true,
        "ui.text.setColor" => {
            let raw = opt_non_empty_str_param(params, &["color"]).map_err(|m| bad_input_pointer_err("/color", m))?.unwrap_or("#000000");
            let rgba = parse_hex_color_arg(raw).ok_or_else(|| bad_input_pointer_err("/color", "`color` must be #RRGGBB or #RRGGBBAA"))?;
            patch.color = Some(rgba);
        }
        "ui.text.setAlign" => {
            let raw = opt_non_empty_str_param(params, &["align"]).map_err(|m| bad_input_pointer_err("/align", m))?.unwrap_or("left");
            patch.align = Some(match raw.to_ascii_lowercase().as_str() {
                "center" => curvebook_text::TextBoxAlign::Center,
                "right" => curvebook_text::TextBoxAlign::Right,
                "left" => curvebook_text::TextBoxAlign::Left,
                _ => return Err(bad_input_pointer_err("/align", "`align` must be left, center, or right")),
            });
        }
        _ => {}
    }
    Ok(patch)
}

pub(super) fn dispatch_ui_text_style(app: &mut UiApp, cmd_id: &str, params: &Value) -> Result<Value, ControlCallError> {
    let _ = opt_usize_param(params, &["annotation_index"]).map_err(|m| bad_input_pointer_err("/annotation_index", m))?;
    if has_non_null_key(params, "item_index") && has_non_null_key(params, "panel_index") {
        return Err(bad_input_pointer_err("/panel_index", format!("{cmd_id} cannot specify both `item_index` and `panel_index`")).into());
    }
    let _ = opt_usize_param(params, &["item_index", "panel_index"]).map_err(|m| bad_input_pointer_err("/item_index", m))?;
    let patch = build_text_style_patch(cmd_id, params)?;
    let has_explicit = resolve_sheet_id_param(params)?.is_some();
    let Some(target) = resolve_selected_text_target(app, params) else {
        return if has_explicit {
            Err(ControlCallError::from("target text box or layout callout not found"))
        } else {
            Ok(json!({ "applied": false, "reason": "select a graph text box or layout callout first" }))
        };
    };
    match target {
        SelectedTextTarget::InlineSession { sheet_id, secondary } => {
            let base_size_pt = app
                .document()
                .graph_sheet(&sheet_id)
                .map(|gs| curvebook_chart::resolve_figure_style(app.document(), &gs.spec))
                .map(|style| {
                    let view = if secondary { &app.egui_views.center_stage.secondary_canvas_view } else { &app.egui_views.canvas_view };
                    match view.inline_text_session.as_ref().map(|s| &s.target) {
                        Some(curvebook_tools::InlineTextTarget::GraphTitle { .. }) => style.title_pt,
                        Some(curvebook_tools::InlineTextTarget::AxisTitle { .. }) => style.axis_title_pt,
                        Some(curvebook_tools::InlineTextTarget::TextBoxAnnotation { .. }) | None => style.annotation_pt,
                    }
                })
                .unwrap_or(10.0);
            let view = if secondary { &mut app.egui_views.center_stage.secondary_canvas_view } else { &mut app.egui_views.canvas_view };
            let Some(session) = view.inline_text_session.as_mut() else {
                return Ok(json!({ "applied": false, "reason": "inline text editor is no longer active" }));
            };
            session.apply_style_patch(base_size_pt, &patch);
            session.needs_focus = true;
            Ok(json!({
                "applied": true,
                "inline_session": true,
                "markup": session.serialized_markup(),
            }))
        }
        SelectedTextTarget::GraphTextBox { sheet_id, ann_index } => {
            let (mut annotations, base_pt) = {
                let doc = app.session.document();
                let Some(gs) = doc.graph_sheet(&sheet_id) else {
                    return Err("graph sheet not found".into());
                };
                let style = curvebook_chart::resolve_figure_style(doc, &gs.spec);
                (gs.spec.annotations.clone(), style.annotation_pt)
            };
            let Some(curvebook_doc::GraphAnnotation::TextBox { markdown, .. }) = annotations.get_mut(ann_index) else {
                return Err("annotation is not a TextBox".into());
            };
            let (next_md, _) = curvebook_text::apply_text_box_style_patch(markdown, base_pt, &patch);
            *markdown = next_md;
            let out = app.execute_command("graph.setSpec", json!({ "sheet_id": sheet_id.as_str(), "spec": { "annotations": annotations } }))?;
            Ok(out.payload)
        }
        SelectedTextTarget::LayoutCallout { sheet_id, item_index } => {
            let mut items = {
                let Some(ls) = app.session.document().layout_sheet(&sheet_id) else {
                    return Err("layout sheet not found".into());
                };
                ls.spec.items.clone()
            };
            let Some(curvebook_doc::LayoutItem::TextCallout { markdown, font_size_pt, .. }) = items.get_mut(item_index) else {
                return Err("layout item is not a TextCallout".into());
            };
            let (next_md, resolved_pt) = curvebook_text::apply_text_box_style_patch(markdown, *font_size_pt, &patch);
            *markdown = next_md;
            if let Some(pt) = resolved_pt {
                *font_size_pt = pt;
            }
            let out = app.execute_command("layout.setSpec", json!({ "sheet_id": sheet_id.as_str(), "spec": { "items": items } }))?;
            Ok(out.payload)
        }
    }
}

fn quick_analysis_preset_for_sheet(ds: &curvebook_doc::DataSheet) -> &'static str {
    let entries = crate::dialogs_canvas::curated_entry_ids_for_table_kind(ds.kind());
    let _first = entries.first().copied().unwrap_or("");
    match ds.kind() {
        curvebook_doc::TableKind::Xy => "linear_regression",
        curvebook_doc::TableKind::Column => {
            let is_paired = matches!(&ds.archetype, curvebook_doc::TableArchetype::Column(t) if t.is_matched());
            if ds.archetype.column_count() == 2 {
                if is_paired { "paired_t" } else { "welch_t" }
            } else if ds.archetype.column_count() >= 3 {
                if is_paired { "rm_one_way_anova" } else { "one_way_anova" }
            } else {
                "descriptive_stats"
            }
        }
        curvebook_doc::TableKind::Grouped => "two_way_anova",
        curvebook_doc::TableKind::Contingency | curvebook_doc::TableKind::PartsOfWhole => "contingency",
        curvebook_doc::TableKind::Survival => "kaplan_meier",
        curvebook_doc::TableKind::MultipleVariables => {
            let cont_count = match &ds.archetype {
                curvebook_doc::TableArchetype::MultipleVariables(mv) => {
                    mv.variables.iter().filter(|v| v.role == curvebook_doc::VariableRole::Continuous).count()
                }
                _ => 0,
            };
            if cont_count >= 2 { "correlation_matrix" } else { "descriptive_stats" }
        }
        curvebook_doc::TableKind::Nested => {
            if ds.archetype.column_count() == 2 {
                "nested_t"
            } else {
                "nested_anova"
            }
        }
    }
}

pub(super) fn dispatch_ui_analyze_quick(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    if has_non_null_key(params, "preset") && has_non_null_key(params, "kind") {
        return Err(bad_input_pointer_err("/kind", "ui.analyze.quick cannot specify both `preset` and `kind`").into());
    }
    let explicit_id = opt_non_empty_str_param(params, &["source_sheet_id", "sheet_id", "sheetId"])?
        .map(|raw| SheetId::try_new(raw).map_err(|err| err.to_string()))
        .transpose()?;
    let has_explicit = explicit_id.is_some();
    if !has_explicit && !crate::control_io::host_routing::is_sheet_stage_interactive(app) {
        return Ok(json!({ "applied": false, "reason": "stage is covered by an overlay or modal" }));
    }
    let (ds_id, preset) = {
        let doc = app.session.document();
        let ds_id = match explicit_id {
            Some(id) => id,
            None => match crate::control_io::host_routing::active_data_sheet_id(doc) {
                Some(id) => id,
                None => {
                    return Ok(
                        json!({ "applied": false, "reason": crate::menus::tooltips::command_disabled_reason_for_app(app, "ui.analyze.quick") }),
                    );
                }
            },
        };
        let Some(ds) = doc.data_sheet(&ds_id) else {
            return Err(format!("data sheet `{}` not found", ds_id.as_str()).into());
        };
        let preset = match opt_non_empty_str_param(params, &["preset", "kind"])? {
            Some(raw) => raw.to_owned(),
            None => quick_analysis_preset_for_sheet(ds).to_owned(),
        };
        (ds_id, preset)
    };
    let out = app.execute_command("analysis.run", json!({ "source_sheet_id": ds_id.as_str(), "kind": preset }))?;
    Ok(out.payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, ResultSheet, ResultStatus, TableArchetype,
        TwoGroupMethod, TwoGroupSpec,
    };
    use curvebook_engine::Session;

    #[test]
    fn cb758_inspect_diagnostics_pins_inspector_in_split_view() {
        let mut doc = ProjectDocument::new("Split Inspect").unwrap();
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
        doc.add_data_sheet(DataSheet::new("d1", "Data", TableArchetype::Column(col)).unwrap()).unwrap();
        let spec =
            AnalysisSpec::new("r1", "d1", AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..Default::default() }))
                .unwrap();
        let mut rs = ResultSheet::new(spec).unwrap();
        rs.status = ResultStatus::UpToDate;
        doc.add_result_sheet(rs).unwrap();

        let mut app = UiApp::from_session(Session::from_document(doc));
        app.execute_command("sheet.select", json!({ "sheet_id": "d1" })).unwrap();
        app.split.enabled = true;
        app.split.secondary_sheet_id = Some(SheetId::new("r1"));
        app.split.inspector_pinned = false;

        let out = dispatch_ui_result_inspect_diagnostics(&mut app, &json!({ "sheet_id": "r1" }), true).unwrap();
        assert_eq!(out["result_sheet_id"], json!("r1"));
        assert!(app.split.inspector_pinned, "Split View inspectDiagnostics must pin inspector");
        assert_eq!(app.split.inspector_target_sheet_id, Some(SheetId::new("r1")));
    }

    #[test]
    fn text_larger_steps_from_drawn_annotation_font_size_cb1883() {
        let mut doc = ProjectDocument::new("Text Size").unwrap();
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
        let ds = DataSheet::new("d1", "Data", TableArchetype::Column(col)).unwrap();
        let mut gs = curvebook_doc::GraphSheet::new_uninitialized_for_data("g1", &ds).unwrap();
        gs.spec.figure_style.type_roles.annotation_pt = Some(12.0);
        gs.spec.annotations.push(curvebook_doc::GraphAnnotation::TextBox {
            markdown: String::from("Note"),
            bounds_pt: curvebook_doc::RectPt::new(20.0, 20.0, 80.0, 24.0),
            bordered: false,
        });
        doc.add_data_sheet(ds).unwrap();
        doc.add_graph_sheet(gs).unwrap();
        doc.select_in_navigator(&SheetId::new("g1")).unwrap();

        let mut app = UiApp::from_session(Session::from_document(doc));
        let _ = super::dispatch_ui_text_style(&mut app, "ui.text.larger", &json!({ "sheet_id": "g1", "annotation_index": 0 })).unwrap();
        let gs = app.document().graph_sheet(&SheetId::new("g1")).unwrap();
        let curvebook_doc::GraphAnnotation::TextBox { markdown, .. } = &gs.spec.annotations[0] else {
            panic!("expected TextBox");
        };
        let (_, font_size_pt, _) = curvebook_text::parse_text_box_directives(markdown);
        assert!(font_size_pt.is_some_and(|pt| pt > 12.0), "larger text on 12pt figure must exceed 12pt, got {font_size_pt:?} ({markdown})");
    }

    /// The menu entry and shortcut (no preset) follow the design the table is marked with.
    #[test]
    fn quick_analysis_runs_matched_tests_on_matched_columns() {
        use curvebook_doc::OneWayMethod;

        for (hint, columns, expected) in [
            (ColumnDesignHint::PairedRepeatedMeasures, 3, OneWayMethod::RepeatedMeasures { geisser_greenhouse: true }),
            (ColumnDesignHint::UnpairedReplicates, 3, OneWayMethod::WelchAnova),
        ] {
            let mut doc = ProjectDocument::new("Quick").unwrap();
            let mut col = ColumnTable::new(hint, columns, 5).unwrap();
            for (c, data_set) in col.data_sets.iter_mut().enumerate() {
                for (r, row) in data_set.cells.iter_mut().enumerate() {
                    row[0] = curvebook_doc::Cell::number((r * 10 + c * 2 + (r * c) % 3) as f64);
                }
            }
            doc.add_data_sheet(DataSheet::new("d1", "Data", TableArchetype::Column(col)).unwrap()).unwrap();
            let mut app = UiApp::from_session(Session::from_document(doc));
            dispatch_ui_analyze_quick(&mut app, &json!({ "sheet_id": "d1" })).unwrap();
            let AnalysisKind::OneWayAnova(spec) = &app.document().result_sheets[0].analysis.kind else { panic!("one-way ANOVA expected") };
            assert_eq!(spec.method, expected);
        }
    }
}
