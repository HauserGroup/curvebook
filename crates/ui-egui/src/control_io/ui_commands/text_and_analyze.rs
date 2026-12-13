//! Result diagnostics/report commands, rich text annotation styling, and quick analysis dispatch.

use curvebook_doc::{ErrorCode, SheetId};
use curvebook_engine::EngineError;
use serde_json::{Value, json};

use crate::UiApp;
use crate::control_io::ControlCallError;
use crate::control_io::params::{
    opt_bool_param, opt_non_empty_str_param, opt_usize_param, resolve_sheet_id_param, resolve_target_data_id, resolve_target_result_sheet_id,
};
use crate::dialogs_canvas::{ActiveInspector, AssumptionDiagnosticBanner};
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
    .with_remediation("Use `ui.result.inspectDiagnostics` to inspect Residuals/Diagnostics tabs or press Cmd+Alt+P to change test parameters explicitly.")
    .into())
}

pub(super) fn dispatch_ui_result_inspect_diagnostics(app: &mut UiApp, params: &Value, from_ui: bool) -> Result<Value, String> {
    let doc = app.document().clone();
    let rs_id = resolve_target_result_sheet_id(&doc, params)?;
    let rs = doc.result_sheet(&rs_id).ok_or_else(|| format!("result sheet `{}` not found", rs_id.as_str()))?;
    app.canvas_dialogs.result_view.sync_with_result(rs);
    let banner = AssumptionDiagnosticBanner::from_result(rs);

    let requested_tab = opt_non_empty_str_param(params, &["tab_id"])?;
    let requested_tab_index = opt_usize_param(params, &["tab_index"])?;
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
        if !app.canvas_dialogs.result_view.select_tab_by_id(rs, tab_id) {
            return Err(format!("result sheet `{}` has no tab `{tab_id}`", rs_id.as_str()));
        }
    } else if let Some(idx) = requested_tab_index {
        if idx >= rs.tabs.len() {
            return Err(format!("tab_index {idx} out of range (sheet has {} tabs)", rs.tabs.len()));
        }
        app.canvas_dialogs.result_view.select_tab(idx, rs.tabs.len());
    } else if let Some(first_detail) = detail_tab_ids.first() {
        let _ = app.canvas_dialogs.result_view.select_tab_by_id(rs, first_detail);
    }
    let active_tab_id = app.canvas_dialogs.result_view.active_tab(rs).map(|t| t.id.clone());

    if from_ui {
        if app.document().active_sheet_id.as_ref() != Some(&rs_id) {
            if app.split.enabled && app.split.contains_sheet(&rs_id) {
                app.split.inspector_pinned = true;
                app.split.inspector_target_sheet_id = Some(rs_id.clone());
                app.split.sync_pin_invariants(&doc);
            } else {
                let prev_active = app.document().active_sheet_id.clone();
                app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": rs_id.as_str() })).map_err(|err| err.to_string())?;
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

#[derive(Clone)]
enum SelectedTextTarget {
    GraphTextBox { sheet_id: SheetId, ann_index: usize },
    LayoutCallout { sheet_id: SheetId, item_index: usize },
}

fn resolve_selected_text_target(app: &UiApp, params: &Value) -> Option<SelectedTextTarget> {
    let doc = app.document();
    let sheet_id = resolve_sheet_id_param(params).ok().flatten().or_else(|| doc.active_sheet_id.clone())?;
    if let Some(gs) = doc.graph_sheet(&sheet_id) {
        let idx = params
            .get("annotation_index")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .or_else(|| app.egui_views.canvas_view.selection_for_sheet(Some(&sheet_id)).1)?;
        if matches!(gs.spec.annotations.get(idx), Some(curvebook_doc::GraphAnnotation::TextBox { .. })) {
            return Some(SelectedTextTarget::GraphTextBox { sheet_id, ann_index: idx });
        }
        return None;
    }
    if let Some(ls) = doc.layout_sheet(&sheet_id) {
        let idx = params
            .get("item_index")
            .or_else(|| params.get("panel_index"))
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .or_else(|| app.egui_views.canvas_view.selection_for_sheet(Some(&sheet_id)).0)?;
        if matches!(ls.spec.items.get(idx), Some(curvebook_doc::LayoutItem::TextCallout { .. })) {
            return Some(SelectedTextTarget::LayoutCallout { sheet_id, item_index: idx });
        }
    }
    None
}

/// Return whether a Graph `TextBox` or Layout `TextCallout` is currently selected for text formatting.
#[must_use]
pub(crate) fn has_selected_text_annotation(app: &UiApp) -> bool {
    resolve_selected_text_target(app, &json!({})).is_some()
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

fn build_text_style_patch(cmd_id: &str, params: &Value) -> Result<curvebook_text::TextBoxStylePatch, String> {
    let mut patch = curvebook_text::TextBoxStylePatch::default();
    match cmd_id {
        "ui.text.setFont" => {
            let font = params.get("font_family").or_else(|| params.get("font")).and_then(Value::as_str).unwrap_or("ChartSans");
            patch.font_family = Some(font.to_owned());
        }
        "ui.text.setSize" => {
            let pt =
                params.get("font_size_pt").or_else(|| params.get("size_pt")).or_else(|| params.get("size")).and_then(Value::as_f64).unwrap_or(10.0);
            if !pt.is_finite() || pt <= 0.0 {
                return Err(String::from("`font_size_pt` must be a finite positive number"));
            }
            patch.font_size_pt = Some(curvebook_math::SafeClamp::clamp_or_lo(pt, 4.0, 96.0));
        }
        "ui.text.larger" => patch.delta_size_pt = Some(2.0),
        "ui.text.smaller" => patch.delta_size_pt = Some(-2.0),
        "ui.text.toggleBold" => patch.toggle_bold = true,
        "ui.text.toggleItalic" => patch.toggle_italic = true,
        "ui.text.toggleUnderline" => patch.toggle_underline = true,
        "ui.text.setColor" => {
            let raw = params.get("color").and_then(Value::as_str).unwrap_or("#000000");
            let rgba = parse_hex_color_arg(raw).ok_or_else(|| String::from("`color` must be #RRGGBB or #RRGGBBAA"))?;
            patch.color = Some(rgba);
        }
        "ui.text.setAlign" => {
            let raw = params.get("align").and_then(Value::as_str).unwrap_or("left");
            patch.align = Some(match raw.to_ascii_lowercase().as_str() {
                "center" => curvebook_text::TextBoxAlign::Center,
                "right" => curvebook_text::TextBoxAlign::Right,
                "left" => curvebook_text::TextBoxAlign::Left,
                _ => return Err(String::from("`align` must be left, center, or right")),
            });
        }
        _ => {}
    }
    Ok(patch)
}

pub(super) fn dispatch_ui_text_style(app: &mut UiApp, cmd_id: &str, params: &Value) -> Result<Value, String> {
    let has_explicit = resolve_sheet_id_param(params)?.is_some();
    let Some(target) = resolve_selected_text_target(app, params) else {
        return if has_explicit {
            Err(String::from("target text box or layout callout not found"))
        } else {
            Ok(json!({ "applied": false, "reason": "select a graph text box or layout callout first" }))
        };
    };
    let patch = build_text_style_patch(cmd_id, params)?;
    let doc = app.document().clone();
    match target {
        SelectedTextTarget::GraphTextBox { sheet_id, ann_index } => {
            let Some(gs) = doc.graph_sheet(&sheet_id) else {
                return Err(String::from("graph sheet not found"));
            };
            let mut annotations = gs.spec.annotations.clone();
            let Some(curvebook_doc::GraphAnnotation::TextBox { markdown, .. }) = annotations.get_mut(ann_index) else {
                return Err(String::from("annotation is not a TextBox"));
            };
            let (next_md, _) = curvebook_text::apply_text_box_style_patch(markdown, 8.5, &patch);
            *markdown = next_md;
            let out = app
                .execute_command("graph.setSpec", json!({ "sheet_id": sheet_id.as_str(), "spec": { "annotations": annotations } }))
                .map_err(|e| e.message().to_owned())?;
            Ok(out.payload)
        }
        SelectedTextTarget::LayoutCallout { sheet_id, item_index } => {
            let Some(ls) = doc.layout_sheet(&sheet_id) else {
                return Err(String::from("layout sheet not found"));
            };
            let mut items = ls.spec.items.clone();
            let Some(curvebook_doc::LayoutItem::TextCallout { markdown, font_size_pt, .. }) = items.get_mut(item_index) else {
                return Err(String::from("layout item is not a TextCallout"));
            };
            let (next_md, resolved_pt) = curvebook_text::apply_text_box_style_patch(markdown, *font_size_pt, &patch);
            *markdown = next_md;
            if let Some(pt) = resolved_pt {
                *font_size_pt = pt;
            }
            let out = app
                .execute_command("layout.setSpec", json!({ "sheet_id": sheet_id.as_str(), "spec": { "items": items } }))
                .map_err(|e| e.message().to_owned())?;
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
            if ds.archetype.column_count() == 2 {
                let is_paired = matches!(
                    &ds.archetype,
                    curvebook_doc::TableArchetype::Column(t)
                        if t.design_hint == curvebook_doc::ColumnDesignHint::PairedRepeatedMeasures
                            && t.subcolumn_mode == curvebook_doc::SubcolumnMode::Single
                );
                if is_paired { "paired_t" } else { "unpaired_t" }
            } else if ds.archetype.column_count() >= 3 {
                "one_way_anova"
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

pub(super) fn dispatch_ui_analyze_quick(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let has_explicit = resolve_sheet_id_param(params)?.is_some();
    let ds_id = match resolve_target_data_id(&doc, params) {
        Ok(id) => id,
        Err(msg) => {
            return if has_explicit { Err(msg) } else { Ok(json!({ "applied": false, "reason": msg })) };
        }
    };
    let Some(ds) = doc.data_sheet(&ds_id) else {
        return Err(format!("data sheet `{}` not found", ds_id.as_str()));
    };
    let preset = match opt_non_empty_str_param(params, &["preset", "kind"])? {
        Some(raw) => raw.to_owned(),
        None => quick_analysis_preset_for_sheet(ds).to_owned(),
    };
    let out =
        app.execute_command("analysis.run", json!({ "source_sheet_id": ds_id.as_str(), "kind": preset })).map_err(|e| e.message().to_owned())?;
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
}
