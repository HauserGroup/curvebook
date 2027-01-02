//! Contextual command parameter synthesis and shared engine-to-UI routing helpers.

use curvebook_doc::{ProjectDocument, SheetId, TableArchetype};
use curvebook_engine::EngineError;
use serde_json::{Map, Value, json};

use crate::UiApp;
use crate::control_io::params::{bad_input_pointer_err, has_non_null_key, opt_non_empty_str_param, opt_usize_param, reject_unknown_keys};
use crate::egui_shell::data_grid::resolve_grid_selection;

use super::classify::{next_locale_code, next_preview_filter_name, next_supported_locale_code, next_theme_mode_name};
use super::sheet_targets::{
    SheetTargetKind, active_data_sheet_id, active_graph_sheet_id, active_layout_sheet_id, active_renderable_sheet_id, active_result_sheet_id,
    first_data_sheet_id, is_sheet_stage_interactive, is_stage_hidden_by_overlay, resolve_data_sheet_id, resolve_graph_sheet_id,
    resolve_layout_sheet_id, resolve_renderable_sheet_id, resolve_result_sheet_id, resolve_sheet_target, sheet_id_obj_or_empty,
};

/// Canonical PascalCase default canvas-preset parameters (`CB-361`).
#[must_use]
pub(crate) fn build_canvas_preset_params(target: Option<SheetId>, variant: Option<&str>, default_preset: &str) -> Value {
    let mut params = sheet_id_obj_or_empty(target);
    if let Some(obj) = params.as_object_mut() {
        obj.insert(String::from("preset"), Value::String(variant.unwrap_or(default_preset).to_owned()));
        obj.insert(String::from("resize_mode"), Value::String(String::from("KeepTypographyPt")));
    }
    params
}

/// Canonical cycling parameters for theme/locale/preview-filter/workspace-preset UI commands (`CB-361`).
#[must_use]
pub(crate) fn cycling_ui_command_params(app: &UiApp, base_cmd: &str, variant: Option<&str>, use_all_locales: bool) -> Option<Value> {
    let params = match base_cmd {
        "ui.theme.set" => json!({ "mode": variant.unwrap_or_else(|| next_theme_mode_name(app.theme.mode)) }),
        "ui.locale.set" => json!({
            "locale": variant.unwrap_or_else(|| {
                if use_all_locales { next_supported_locale_code(&app.locale) } else { next_locale_code(&app.locale) }
            }),
        }),
        "ui.previewFilter.set" => json!({ "filter": variant.unwrap_or_else(|| next_preview_filter_name(app.preview_filter)) }),
        "ui.workspace.preset" => json!({ "preset": variant.unwrap_or_else(|| app.next_workspace_preset().as_str()) }),
        _ => return None,
    };
    Some(params)
}

/// Canonical `ui.brush.point` parameters built from active [`UiApp`] grid/brush state (`CB-361`).
#[must_use]
pub(crate) fn build_brush_point_params(app: &UiApp, clear_when_missing: bool) -> Value {
    let doc = app.document();
    if clear_when_missing {
        let data_id = first_data_sheet_id(doc);
        return match data_id.and_then(|id| app.grid.active_cell_for_sheet(&id).map(|c| (id, c))) {
            Some((id, c)) => json!({ "sheet_id": id.as_str(), "row": c.row, "col": c.col, "subcol": c.subcol }),
            None => json!({ "clear": true }),
        };
    }
    let data_id = resolve_data_sheet_id(doc);
    let active_for_sheet = data_id.as_ref().and_then(|id| app.grid.active_cell_for_sheet(id));
    match (data_id, active_for_sheet, app.brushed_cell.as_ref()) {
        (Some(id), Some(c), _) => json!({ "sheet_id": id.as_str(), "row": c.row, "col": c.col, "subcol": c.subcol }),
        (_, None, Some(b)) => json!({ "sheet_id": b.sheet_id.as_str(), "row": b.row, "col": b.col, "subcol": b.subcol }),
        (Some(id), None, None) => json!({ "sheet_id": id.as_str(), "row": 0, "col": 0, "subcol": 0 }),
        (None, _, _) => json!({}),
    }
}

/// Canonical default `ui.brush.point` parameters when only a [`ProjectDocument`] is available (`CB-361`).
#[must_use]
pub(crate) fn build_brush_point_params_for_doc(doc: &ProjectDocument) -> Value {
    match first_data_sheet_id(doc) {
        Some(id) => json!({ "sheet_id": id.as_str(), "row": 0, "col": 0, "subcol": 0 }),
        None => json!({}),
    }
}

/// Default `info.create` payload when invoked from GUI menus, Navigator `+`, or shortcuts:
/// pairs with the active unfrozen unpaired `DataSheet` when one is active, or creates a
/// standalone `InfoSheet` otherwise.
#[must_use]
pub(crate) fn default_info_create_params(doc: &ProjectDocument) -> Value {
    if let Some(ds) = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id))
        && ds.info_sheet_id.is_none()
        && !ds.frozen
    {
        json!({ "linked_data_sheet_id": ds.id.as_str() })
    } else {
        json!({})
    }
}

/// Canonical sheet-target class for single-target UI modal/action commands (`CB-361`).
#[must_use]
pub(crate) fn ui_command_sheet_target(command_id: &str) -> Option<SheetTargetKind> {
    match command_id {
        "ui.inspector.open"
        | "ui.inspector.openAxes"
        | "ui.changeGraphType.open"
        | "ui.formatPoints.open"
        | "ui.applyStyleFrom.open"
        | "edit.copyGraphStyle"
        | "ui.graph.pairwise.open"
        | "ui.graph.bubblePlot.open"
        | "ui.graph.insertModelEquation" => Some(SheetTargetKind::Graph),
        "edit.pasteGraphStyle" => Some(SheetTargetKind::ActiveGraph),
        "ui.layout.composer.open" | "ui.layout.equalizeScaling.open" => Some(SheetTargetKind::Layout),
        "ui.layout.distribute" => Some(SheetTargetKind::ActiveLayout),
        "ui.editParams.open"
        | "ui.result.copyMethodsReport"
        | "ui.result.copyAiBundle"
        | "ui.result.inspectDiagnostics"
        | "ui.export.resultsCsv.open" => Some(SheetTargetKind::Result),
        "ui.result.appendClusterColumn" => Some(SheetTargetKind::ActiveResult),
        "ui.select.all"
        | "ui.select.row"
        | "ui.select.column"
        | "ui.select.xColumn"
        | "ui.select.excludedCells"
        | "ui.table.convertArchetype.open" => Some(SheetTargetKind::ActiveData),
        "ui.analyze.open" | "ui.graph.create.open" | "ui.export.tableCsv.open" => Some(SheetTargetKind::Data),
        "ui.table.openFormulaBar" => Some(SheetTargetKind::ActiveMv),
        "ui.clonePipeline.open" | "ui.print.open" => Some(SheetTargetKind::Any),
        "ui.canvas.preflight" | "ui.export.figure.open" | "ui.embeddedTable.format.open" | "ui.image.format.open" | "ui.clipboard.copyForSlides" => {
            Some(SheetTargetKind::Renderable)
        }
        "ui.graph.updateFigureStyle" => Some(SheetTargetKind::ActiveRenderable),
        _ => None,
    }
}

/// Canonical shared engine-command -> interactive UI modal routes shared between host routing and
/// Command Palette / shell routing (`CB-361`).
#[must_use]
pub(crate) fn shared_engine_to_ui_route(doc: &ProjectDocument, base_cmd: &str, variant: Option<&str>) -> Option<(String, Value)> {
    let ui_sheet = |id: &str, target: SheetTargetKind| Some((id.to_owned(), sheet_id_obj_or_empty(resolve_sheet_target(doc, target))));
    match base_cmd {
        "analysis.add" | "analysis.run" | "stats.run" | "fit.run" | "stats.pvalueStack" => ui_sheet("ui.analyze.open", SheetTargetKind::Data),
        "sheet.extractResultTab" => ui_sheet("ui.analyze.open", SheetTargetKind::ResultOrData),
        "sheet.clonePipeline" => ui_sheet("ui.clonePipeline.open", SheetTargetKind::Any),
        "graph.setKind" => ui_sheet("ui.changeGraphType.open", SheetTargetKind::Graph),
        "graph.setSpec" | "graph.setSeries" => Some(inspector_tab_params(doc, "data")),
        "graph.setAxes" | "graph.setAdditionalTicks" => Some(inspector_tab_params(doc, "axes")),
        "graph.addComparisonBrackets" | "graph.setCompactLetterDisplay" => ui_sheet("ui.graph.pairwise.open", SheetTargetKind::Graph),
        "graph.setRegressionOverlay" => ui_sheet("ui.graph.insertModelEquation", SheetTargetKind::Graph),
        "graph.addAnnotation" => ui_sheet("ui.graph.insertModelEquation", SheetTargetKind::ActiveGraph),
        "graph.formatSelectedPoints" => ui_sheet("ui.formatPoints.open", SheetTargetKind::Graph),
        "graph.applyCanvasPreset" => active_graph_sheet_id(doc)
            .filter(|id| !doc.is_sheet_frozen(id))
            .map(|id| (String::from("ui.canvas.applyPreset"), build_canvas_preset_params(Some(id), variant, "SingleColumn88mm"))),
        "layout.applyCanvasPreset" => active_layout_sheet_id(doc)
            .filter(|id| !doc.is_sheet_frozen(id))
            .map(|id| (String::from("ui.canvas.applyPreset"), build_canvas_preset_params(Some(id), variant, "DoubleColumn180mm"))),
        "graph.preflightCheck" => ui_sheet("ui.canvas.preflight", SheetTargetKind::Renderable),
        "layout.setSpec" => ui_sheet("ui.layout.composer.open", SheetTargetKind::Layout),
        "layout.addPanel" => ui_sheet("ui.layout.composer.open", SheetTargetKind::ActiveLayout),
        "table.excludeCellsWithReason" => Some((String::from("ui.grid.excludeWithReason"), json!({}))),
        "table.randomizeGroups" => Some((String::from("ui.table.randomizeGroups"), json!({}))),
        "table.randomSampleRows" => {
            let params = active_data_sheet_id(doc).map_or_else(|| json!({}), |id| json!({ "source_sheet_id": id.as_str() }));
            Some((String::from("ui.table.randomSampleRows"), params))
        }
        "table.simulateDistributions" => Some((String::from("ui.table.simulateDistributions"), json!({}))),
        "table.convertArchetype" | "table.setSubcolumnMode" => ui_sheet("ui.table.convertArchetype.open", SheetTargetKind::ActiveData),
        "table.importPlateMap" => Some((String::from("ui.import.reshape.open"), json!({ "mode": "Plate96" }))),
        "table.importTidyLong" => Some((String::from("ui.import.reshape.open"), json!({ "mode": "TidyLongPivot" }))),
        "table.setCalculatedVariable" => ui_sheet("ui.table.openFormulaBar", SheetTargetKind::ActiveMv),
        _ => None,
    }
}

fn inspector_tab_params(doc: &ProjectDocument, tab: &str) -> (String, Value) {
    let mut params = sheet_id_obj_or_empty(resolve_graph_sheet_id(doc));
    if let Some(obj) = params.as_object_mut() {
        obj.insert(String::from("tab"), Value::String(tab.to_owned()));
    }
    (String::from("ui.inspector.open"), params)
}

/// Canonical sheet-parameterized engine command payload builder shared by host routing (with
/// `require_target = true`) and Command Palette routing (with `require_target = false`) (`CB-361`).
pub(crate) fn build_shared_sheet_engine_params(doc: &ProjectDocument, command_id: &str, require_target: bool) -> Result<Option<Value>, String> {
    if command_id == "layout.alignOrigins" {
        return match active_layout_sheet_id(doc).filter(|id| !doc.is_sheet_frozen(id)) {
            Some(id) => Ok(Some(json!({ "sheet_id": id.as_str(), "align": true, "normalize_bounds": true }))),
            None if require_target => Err(String::from("no active layout sheet available for `layout.alignOrigins`")),
            None => Ok(Some(json!({ "align": true, "normalize_bounds": true }))),
        };
    }
    let (target_kind, key, missing_kind): (SheetTargetKind, &str, &str) = match command_id {
        "sheet.duplicate"
        | "sheet.duplicateFamily"
        | "sheet.freeze"
        | "sheet.unfreeze"
        | "sheet.setColorTag"
        | "sheet.select"
        | "sheet.clearOrigin"
        | "sheet.addFloatingNote" => (SheetTargetKind::Any, "sheet_id", "active"),
        "graph.create" => (SheetTargetKind::Data, "data_sheet_id", "data"),
        "graph.initialize" => (SheetTargetKind::UninitOrGraph, "sheet_id", "graph"),
        "export.svg" | "export.pdf" | "export.png" | "export.tiff" | "export.jpg" => (SheetTargetKind::Renderable, "sheet_id", "graph or layout"),
        "graph.exportSvg" | "graph.exportPdf" | "graph.exportPng" | "graph.exportEmf" => (SheetTargetKind::Graph, "sheet_id", "graph"),
        "layout.exportEmf" => (SheetTargetKind::Layout, "sheet_id", "layout"),
        "table.exportCsv" => (SheetTargetKind::DataOrResultActiveFirst, "sheet_id", "data or result"),
        "analysis.exportJson" | "analysis.exportCsv" => (SheetTargetKind::Result, "sheet_id", "result"),
        "result.generateReport" => (SheetTargetKind::Result, "result_sheet_id", "result"),
        _ => return Ok(None),
    };
    let mut obj = Map::new();
    match resolve_sheet_target(doc, target_kind) {
        Some(id) => {
            obj.insert(key.to_owned(), Value::String(id.as_str().to_owned()));
        }
        None if require_target => return Err(format!("no {missing_kind} sheet available for `{command_id}`")),
        None => {}
    }
    Ok(Some(Value::Object(obj)))
}

/// Return whether `overrides` specifies an explicit target sheet or row-range scope for row sorting
/// (so callers targeting a non-active sheet or a row slice outside a linked region are validated by
/// `table.sortRows` itself rather than rejected by the active-sheet full-table guard).
#[must_use]
pub(crate) fn sort_rows_has_explicit_scope(overrides: Option<&Value>) -> bool {
    overrides.and_then(Value::as_object).is_some_and(|o| {
        o.get("sheet_id").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty()) || o.get("row_start").is_some() || o.get("row_end").is_some()
    })
}

/// Strictly validate and build `table.sortRows` JSON parameters for control/UI dispatch.
///
/// Rejects unknown keys, wrong parameter types, and mode-inapplicable `col`/`subcol` fields.
pub(crate) fn build_sort_rows_params_validated(app: &UiApp, command_id: &str, overrides: Option<&Value>) -> Result<Value, EngineError> {
    if let Some(ov) = overrides {
        let allowed: &[&str] = if command_id == "ui.table.sortByRowTitles" {
            &["sheet_id", "sheetId", "by", "direction", "empty_placement", "row_start", "row_end"]
        } else {
            &["sheet_id", "sheetId", "by", "col", "subcol", "direction", "empty_placement", "row_start", "row_end"]
        };
        reject_unknown_keys(ov, command_id, allowed)?;
        if has_non_null_key(ov, "sheet_id") && has_non_null_key(ov, "sheetId") {
            return Err(bad_input_pointer_err("/sheetId", format!("{command_id} cannot specify both `sheet_id` and `sheetId`")));
        }
        let _ = opt_non_empty_str_param(ov, &["sheet_id", "sheetId"]).map_err(|m| bad_input_pointer_err("/sheet_id", m))?;
        let explicit_by = opt_non_empty_str_param(ov, &["by"]).map_err(|m| bad_input_pointer_err("/by", m))?;
        let explicit_col = opt_usize_param(ov, &["col"]).map_err(|m| bad_input_pointer_err("/col", m))?;
        let explicit_subcol = opt_usize_param(ov, &["subcol"]).map_err(|m| bad_input_pointer_err("/subcol", m))?;
        let _ = opt_non_empty_str_param(ov, &["direction"]).map_err(|m| bad_input_pointer_err("/direction", m))?;
        let _ = opt_non_empty_str_param(ov, &["empty_placement"]).map_err(|m| bad_input_pointer_err("/empty_placement", m))?;
        let _ = opt_usize_param(ov, &["row_start"]).map_err(|m| bad_input_pointer_err("/row_start", m))?;
        let _ = opt_usize_param(ov, &["row_end"]).map_err(|m| bad_input_pointer_err("/row_end", m))?;

        if let Some(by) = explicit_by {
            if !matches!(by, "column" | "x" | "row_title") {
                return Err(bad_input_pointer_err("/by", format!("unsupported sort `by` mode `{by}`; expected column, x, or row_title")));
            }
            if command_id == "ui.table.sortByRowTitles" && by != "row_title" {
                return Err(bad_input_pointer_err("/by", "ui.table.sortByRowTitles requires `by: \"row_title\"`"));
            }
        }
        let params = build_sort_rows_params(app, command_id, Some(ov));
        let resolved_by = params.get("by").and_then(Value::as_str).unwrap_or("column");
        if explicit_col.is_some() && resolved_by != "column" {
            return Err(bad_input_pointer_err("/col", format!("`col` does not apply when sorting by `{resolved_by}`")));
        }
        if explicit_subcol.is_some() && resolved_by == "row_title" {
            return Err(bad_input_pointer_err("/subcol", "`subcol` does not apply when sorting by `row_title`"));
        }
        if let Some(sid) = opt_non_empty_str_param(ov, &["sheetId"]).map_err(|m| bad_input_pointer_err("/sheetId", m))?
            && let Value::Object(mut map) = params
        {
            map.insert(String::from("sheet_id"), Value::String(sid.to_owned()));
            return Ok(Value::Object(map));
        }
        return Ok(params);
    }
    Ok(build_sort_rows_params(app, command_id, None))
}

/// Build `table.sortRows` JSON parameters for `ui.table.sortRowsAsc`, `ui.table.sortRowsDesc`,
/// `ui.table.sortByRowTitles`, or `table.sortRows`, emitting strictly the schema keys accepted by
/// `table.sortRows` (`sheet_id`, `by`, `col`, `subcol`, `direction`, `empty_placement`,
/// `row_start`, `row_end`).
#[must_use]
pub fn build_sort_rows_params(app: &UiApp, command_id: &str, overrides: Option<&Value>) -> Value {
    let doc = app.document();
    let ov_obj = overrides.and_then(Value::as_object);
    let mut out = Map::new();

    let resolved_sheet_id = ov_obj
        .and_then(|o| o.get("sheet_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| (!is_stage_hidden_by_overlay(app)).then(|| active_data_sheet_id(doc)).flatten().map(|id| id.as_str().to_owned()));

    let target_ds = resolved_sheet_id.as_deref().and_then(|s| SheetId::try_new(s).ok()).and_then(|sid| doc.data_sheet(&sid));
    if let Some(ref sid_str) = resolved_sheet_id {
        out.insert(String::from("sheet_id"), Value::String(sid_str.clone()));
    }

    let explicit_by = ov_obj.and_then(|o| o.get("by")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let has_x_col = target_ds.is_some_and(|ds| matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_)));
    let active_on_x = target_ds.is_some_and(|ds| has_x_col && app.grid.active_x_cell_for_sheet(&ds.id).is_some());

    let by = if let Some(b) = explicit_by {
        b
    } else if command_id == "ui.table.sortByRowTitles" {
        "row_title"
    } else if active_on_x {
        "x"
    } else {
        "column"
    };
    out.insert(String::from("by"), Value::String(by.to_owned()));

    if by == "column" {
        let explicit_col = ov_obj.and_then(|o| o.get("col")).and_then(Value::as_u64);
        let col_u64 = explicit_col.unwrap_or_else(|| {
            let active_col = target_ds.and_then(|ds| app.grid.active_cell_for_sheet(&ds.id)).map_or(0, |c| c.col);
            let max_col = target_ds.map_or(0, |ds| ds.archetype.column_count().saturating_sub(1));
            active_col.min(max_col) as u64
        });
        out.insert(String::from("col"), json!(col_u64));
    }
    if matches!(by, "column" | "x")
        && let Some(subcol) = ov_obj.and_then(|o| o.get("subcol")).and_then(Value::as_u64)
    {
        out.insert(String::from("subcol"), json!(subcol));
    }

    let default_dir = if command_id == "ui.table.sortRowsDesc" { "desc" } else { "asc" };
    let direction = ov_obj.and_then(|o| o.get("direction")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or(default_dir);
    out.insert(String::from("direction"), Value::String(direction.to_owned()));

    if let Some(ep) = ov_obj.and_then(|o| o.get("empty_placement")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        out.insert(String::from("empty_placement"), Value::String(ep.to_owned()));
    }
    if let Some(rs) = ov_obj.and_then(|o| o.get("row_start")).and_then(Value::as_u64) {
        out.insert(String::from("row_start"), json!(rs));
    }
    if let Some(re) = ov_obj.and_then(|o| o.get("row_end")).and_then(Value::as_u64) {
        out.insert(String::from("row_end"), json!(re));
    }

    Value::Object(out)
}

/// Build contextual default parameters for menu/toolbar/palette commands (always returns a JSON object, never `Value::Null`).
#[must_use]
pub fn contextual_command_params(app: &UiApp, command_id: &str) -> Value {
    if !is_sheet_stage_interactive(app) && crate::menus::tooltips::command_requires_visible_stage(command_id) {
        return json!({});
    }
    let doc = app.document();
    let active_sheet = doc.active_sheet_id.as_ref().map(SheetId::as_str);
    let active_data = first_data_sheet_id(doc);
    let active_graph = resolve_graph_sheet_id(doc);
    let strict_graph = active_graph_sheet_id(doc);
    let active_layout = resolve_layout_sheet_id(doc);
    let strict_layout = active_layout_sheet_id(doc);
    let active_render = resolve_renderable_sheet_id(doc);
    let strict_render = active_renderable_sheet_id(doc);
    let active_result = resolve_result_sheet_id(doc);
    let strict_result = active_result_sheet_id(doc);

    let data_str = active_data.as_ref().map(SheetId::as_str);
    let graph_str = active_graph.as_ref().map(SheetId::as_str);
    let strict_graph_str = strict_graph.as_ref().map(SheetId::as_str);
    let layout_str = active_layout.as_ref().map(SheetId::as_str);
    let strict_layout_str = strict_layout.as_ref().map(SheetId::as_str);
    let render_str = active_render.as_ref().map(SheetId::as_str);
    let strict_render_str = strict_render.as_ref().map(SheetId::as_str);
    let result_str = active_result.as_ref().map(SheetId::as_str);
    let strict_result_str = strict_result.as_ref().map(SheetId::as_str);

    match command_id {
        "sheet.createData" => json!({ "kind": "xy", "title": "Data Table", "auto_family": true }),
        "sheet.rename" => json!({ "sheet_id": active_sheet, "title": "Renamed Sheet" }),
        "sheet.duplicate"
        | "sheet.duplicateFamily"
        | "sheet.clonePipeline"
        | "sheet.delete"
        | "sheet.freeze"
        | "sheet.unfreeze"
        | "sheet.setColorTag"
        | "sheet.select"
        | "sheet.addFloatingNote" => {
            json!({ "sheet_id": active_sheet })
        }
        "sheet.extractResultTab" => json!({ "result_sheet_id": result_str }),
        "graph.create" => json!({ "data_sheet_id": data_str, "title": "Graph" }),
        "graph.initialize" | "graph.preflightCheck" | "graph.setAxes" | "graph.setKind" | "graph.setSpec" | "graph.setSeries" => {
            json!({ "sheet_id": graph_str })
        }
        "graph.restoreAdvisories" => sheet_id_obj_or_empty(strict_graph),
        "graph.updateFigureStyle" => json!({ "sheet_id": strict_render_str }),
        "graph.dismissAdvisory" => json!({ "sheet_id": strict_graph_str, "code": "advisory_overplotting" }),
        "graph.editCaption" => json!({ "sheet_id": strict_graph_str, "action": "sync" }),
        "graph.setDirectLabelOffset" => json!({ "sheet_id": strict_graph_str, "series_index": 0, "offset_pt": [0.0, 0.0] }),
        "graph.linkAxes" => json!({ "axis": "y", "sheet_ids": strict_graph_str.into_iter().collect::<Vec<_>>() }),
        "graph.unlinkAxes" => json!({ "sheet_id": strict_graph_str, "axis": "y" }),
        "graph.addAnnotation" => json!({ "sheet_id": strict_graph_str, "text": "Annotation", "x_pt": 72.0, "y_pt": 72.0 }),
        "graph.applyStyleFrom" => json!({
            "target_sheet_id": graph_str,
            "source_sheet_id": doc.graph_sheets.first().map(|s| s.id.as_str()),
        }),
        "graph.applyCanvasPreset" => build_canvas_preset_params(strict_graph, None, "SingleColumn88mm"),
        "ui.canvas.applyPreset" => build_canvas_preset_params(strict_render, None, "SingleColumn88mm"),
        "layout.create" => json!({ "title": "Layout" }),
        "layout.alignOrigins" => json!({ "sheet_id": strict_layout_str, "align": true, "normalize_bounds": true }),
        "layout.applyCanvasPreset" => build_canvas_preset_params(strict_layout, None, "DoubleColumn180mm"),
        "layout.addPanel" => json!({ "sheet_id": strict_layout_str }),
        "layout.setSpec" => json!({ "sheet_id": layout_str }),
        "table.clearCells" | "table.excludeCells" => {
            let sheet_sid = active_data_sheet_id(doc);
            let data_str = sheet_sid.as_ref().map(SheetId::as_str);
            let active = sheet_sid.as_ref().and_then(|sid| app.grid.active_cell_for_sheet(sid));
            let selection = sheet_sid.as_ref().and_then(|sid| doc.data_sheet(sid)).and_then(|ds| resolve_grid_selection(app, ds));
            match selection {
                Some(selection) if !selection.is_single_cell() => {
                    let (target, cells) = selection.command_target();
                    json!({ "sheet_id": data_str, target: cells })
                }
                _ => match active {
                    Some(c) => json!({ "sheet_id": data_str, "cells": [{ "row": c.row, "col": c.col, "subcol": c.subcol }] }),
                    None => json!({ "sheet_id": data_str }),
                },
            }
        }
        "ui.grid.excludeWithReason" => json!({}),
        "ui.select.all" | "ui.select.row" | "ui.select.column" | "ui.select.xColumn" | "ui.select.excludedCells" => {
            sheet_id_obj_or_empty(active_data_sheet_id(doc))
        }
        "table.pasteTranspose" => sheet_id_obj_or_empty(active_data_sheet_id(doc)),
        "table.sortRows" | "ui.table.sortRowsAsc" | "ui.table.sortRowsDesc" | "ui.table.sortByRowTitles" => {
            build_sort_rows_params(app, command_id, None)
        }
        "table.exclusionAuditReport" | "table.exportCsv" => json!({ "sheet_id": data_str }),
        "export.svg" | "graph.exportSvg" | "export.pdf" | "graph.exportPdf" | "export.png" | "graph.exportPng" | "export.tiff" | "export.jpg"
        | "graph.exportEmf" | "layout.exportEmf" | "ui.print.open" | "file.print" => json!({ "sheet_id": render_str }),
        "analysis.run" | "stats.run" | "fit.run" | "transform.run" | "analysis.add" => {
            json!({ "source_sheet_id": data_str, "kind": "descriptive_stats" })
        }
        "analysis.exportJson" | "analysis.exportCsv" | "ui.result.copyMethodsReport" | "ui.result.copyAiBundle" | "ui.result.inspectDiagnostics" => {
            json!({ "sheet_id": result_str })
        }
        "ui.result.appendClusterColumn" => json!({ "sheet_id": strict_result_str }),
        "result.generateReport" => json!({ "result_sheet_id": result_str }),
        "project.createCheckpoint" => json!({ "name": "Checkpoint" }),
        "ui.theme.set" | "ui.locale.set" | "ui.previewFilter.set" | "ui.workspace.preset" => {
            cycling_ui_command_params(app, command_id, None, true).unwrap_or_else(|| json!({}))
        }
        "ui.brush.point" => build_brush_point_params(app, true),
        _ => json!({}),
    }
}
