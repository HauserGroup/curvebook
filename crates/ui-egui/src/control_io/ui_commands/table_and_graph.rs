//! Data table, info sheet, graph, and layout UI command handlers.

use curvebook_doc::{
    AnalysisKind, CanvasResizeMode, ErrorCode, FigureCanvasPreset, MultipleVariablesTable, MultivariateSpec, ResultCell, ResultSheet, TableArchetype,
};
use curvebook_engine::EngineError;
use serde_json::{Value, json};

use crate::UiApp;
use crate::control_io::params::{
    bad_input_pointer_err, has_non_null_key, opt_bool_param, opt_non_empty_str_param, opt_str_param, opt_u16_bounded_param, opt_usize_param,
    require_params_object_or_null, resolve_renderable_sheet_id, resolve_sheet_id_param, resolve_target_data_id, resolve_target_graph_id,
};
use crate::control_io::{ControlCallError, host_routing};

fn ensure_visible_stage_if_implicit(app: &UiApp, has_explicit_sheet: bool, cmd: &str) -> Result<(), ControlCallError> {
    if !has_explicit_sheet && !host_routing::is_sheet_stage_interactive(app) {
        return Err(ControlCallError::from(EngineError::with_code(
            ErrorCode::Conflict,
            crate::menus::tooltips::command_disabled_reason_for_app(app, cmd),
        )));
    }
    Ok(())
}

pub(super) fn dispatch_ui_sort_rows(app: &mut UiApp, command_id: &str, params: &Value) -> Result<Value, ControlCallError> {
    let overrides = (!params.is_null()).then_some(params);
    let sort_params = host_routing::build_sort_rows_params_validated(app, command_id, overrides)?;
    let has_explicit = host_routing::sort_rows_has_explicit_scope(overrides);
    ensure_visible_stage_if_implicit(app, has_explicit, command_id)?;
    if !has_explicit && let Some(reason) = crate::menus::tooltips::sort_rows_disabled_reason(app.document()) {
        return Err(ControlCallError::from(EngineError::with_code(ErrorCode::Conflict, reason)));
    }
    let outcome = app.execute_session_ui_cmd("table.sortRows", sort_params)?;
    app.sync_views();
    Ok(outcome.payload)
}

pub(super) fn dispatch_ui_reverse_rows(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    if has_non_null_key(params, "start_row") && has_non_null_key(params, "row_start") {
        return Err(bad_input_pointer_err("/row_start", "ui.table.reverseRows cannot specify both `start_row` and `row_start`").into());
    }
    if has_non_null_key(params, "end_row") && has_non_null_key(params, "row_end") {
        return Err(bad_input_pointer_err("/row_end", "ui.table.reverseRows cannot specify both `end_row` and `row_end`").into());
    }
    let sheet_id = match resolve_sheet_id_param(params).map_err(ControlCallError::from)? {
        Some(id) => id,
        None => {
            ensure_visible_stage_if_implicit(app, false, "ui.table.reverseRows")?;
            if let Some(reason) = crate::menus::tooltips::sort_rows_disabled_reason(app.document()) {
                return Err(ControlCallError::from(EngineError::with_code(ErrorCode::Conflict, reason)));
            }
            resolve_target_data_id(app.document(), params).map_err(ControlCallError::from)?
        }
    };
    let mut payload = serde_json::Map::new();
    payload.insert(String::from("sheet_id"), json!(sheet_id.as_str()));
    if let Some(start_row) = opt_usize_param(params, &["start_row", "row_start"]).map_err(ControlCallError::from)? {
        payload.insert(String::from("start_row"), json!(start_row));
    }
    if let Some(end_row) = opt_usize_param(params, &["end_row", "row_end"]).map_err(ControlCallError::from)? {
        payload.insert(String::from("end_row"), json!(end_row));
    }
    let outcome = app.execute_session_ui_cmd("table.reverseRows", Value::Object(payload))?;
    app.sync_views();
    Ok(outcome.payload)
}

pub(super) fn dispatch_ui_delete_rows(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let has_rows = has_non_null_key(params, "rows");
    let start_row = opt_usize_param(params, &["start_row"]).map_err(|m| bad_input_pointer_err("/start_row", m))?;
    let count = opt_usize_param(params, &["count"]).map_err(|m| bad_input_pointer_err("/count", m))?;
    if has_rows && start_row.is_some() {
        return Err(bad_input_pointer_err("/start_row", "ui.table.deleteRows cannot combine `rows` with `start_row`").into());
    }
    if has_rows && count.is_some() {
        return Err(bad_input_pointer_err("/count", "ui.table.deleteRows cannot combine `rows` with `count`").into());
    }
    if count.is_some() && start_row.is_none() {
        return Err(bad_input_pointer_err("/count", "ui.table.deleteRows requires `start_row` when `count` is specified").into());
    }
    let explicit = resolve_sheet_id_param(params).map_err(ControlCallError::from)?;
    ensure_visible_stage_if_implicit(app, explicit.is_some(), "ui.table.deleteRows")?;
    let doc = app.document();
    let sheet_id = match explicit {
        Some(id) => id,
        None => doc
            .active_sheet_id
            .clone()
            .filter(|id| doc.data_sheet(id).is_some())
            .ok_or_else(|| ControlCallError::from(crate::menus::tooltips::command_disabled_reason_for_app(app, "ui.table.deleteRows")))?,
    };
    let ds = doc.data_sheet(&sheet_id).ok_or_else(|| format!("data sheet `{}` not found", sheet_id.as_str()))?;
    let mut payload = serde_json::Map::new();
    payload.insert(String::from("sheet_id"), json!(sheet_id.as_str()));
    if let Some(raw_rows) = params.get("rows").filter(|v| !v.is_null()) {
        payload.insert(String::from("rows"), raw_rows.clone());
    } else if let Some(start_row) = start_row {
        payload.insert(String::from("start_row"), json!(start_row));
        if let Some(count) = count {
            payload.insert(String::from("count"), json!(count));
        }
    } else {
        let mut selected_rows: Vec<usize> = app.grid.all_selected_coords(ds).into_iter().map(|c| c.row).collect();
        if selected_rows.is_empty()
            && let Some(((ar, _), (xr, _))) = app.grid.active_x_range_for_sheet(&sheet_id)
        {
            selected_rows.extend(ar.min(xr)..=ar.max(xr));
        }
        if selected_rows.is_empty()
            && let Some(active) = app.grid.active_cell_for_sheet(&sheet_id)
        {
            selected_rows.push(active.row);
        }
        selected_rows.sort_unstable();
        selected_rows.dedup();
        if selected_rows.is_empty() {
            return Err(ControlCallError::from(crate::i18n::tr(&app.locale, "studio.disabled.select_cells_first")));
        }
        payload.insert(String::from("rows"), json!(selected_rows));
    }
    let outcome = app.execute_session_ui_cmd("table.deleteRows", Value::Object(payload))?;
    app.sync_views();
    Ok(outcome.payload)
}

pub(super) fn dispatch_ui_delete_columns(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let has_cols = has_non_null_key(params, "cols");
    let col = opt_usize_param(params, &["col"]).map_err(|m| bad_input_pointer_err("/col", m))?;
    if has_cols && col.is_some() {
        return Err(bad_input_pointer_err("/col", "ui.table.deleteColumns cannot combine `cols` with `col`").into());
    }
    let explicit = resolve_sheet_id_param(params).map_err(ControlCallError::from)?;
    ensure_visible_stage_if_implicit(app, explicit.is_some(), "ui.table.deleteColumns")?;
    let doc = app.document();
    let sheet_id = match explicit {
        Some(id) => id,
        None => doc
            .active_sheet_id
            .clone()
            .filter(|id| doc.data_sheet(id).is_some())
            .ok_or_else(|| ControlCallError::from(crate::menus::tooltips::command_disabled_reason_for_app(app, "ui.table.deleteColumns")))?,
    };
    let ds = doc.data_sheet(&sheet_id).ok_or_else(|| format!("data sheet `{}` not found", sheet_id.as_str()))?;
    let mut payload = serde_json::Map::new();
    payload.insert(String::from("sheet_id"), json!(sheet_id.as_str()));
    if let Some(raw_cols) = params.get("cols").filter(|v| !v.is_null()) {
        payload.insert(String::from("cols"), raw_cols.clone());
    } else if let Some(col) = col {
        payload.insert(String::from("col"), json!(col));
    } else {
        let mut selected_cols: Vec<usize> = app.grid.all_selected_coords(ds).into_iter().map(|c| c.col).collect();
        if selected_cols.is_empty()
            && let Some(active) = app.grid.active_cell_for_sheet(&sheet_id)
        {
            selected_cols.push(active.col);
        }
        selected_cols.sort_unstable();
        selected_cols.dedup();
        if selected_cols.is_empty() {
            return Err(ControlCallError::from(crate::i18n::tr(&app.locale, "studio.disabled.select_cells_first")));
        }
        payload.insert(String::from("cols"), json!(selected_cols));
    }
    let outcome = app.execute_session_ui_cmd("table.deleteColumns", Value::Object(payload))?;
    app.sync_views();
    Ok(outcome.payload)
}

pub(super) fn dispatch_ui_canvas_apply_preset(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let explicit = resolve_sheet_id_param(params).map_err(ControlCallError::from)?;
    ensure_visible_stage_if_implicit(app, explicit.is_some(), "ui.canvas.applyPreset")?;
    let sheet_id = match explicit {
        Some(id) => {
            if !host_routing::is_renderable_sheet(app.document(), &id) {
                return Err(ControlCallError::from(format!("graph or layout sheet `{}` not found", id.as_str())));
            }
            id
        }
        None => host_routing::active_renderable_sheet_id(app.document()).ok_or_else(|| {
            ControlCallError::from(EngineError::with_code(
                ErrorCode::Conflict,
                crate::menus::tooltips::command_disabled_reason_for_app(app, "ui.canvas.applyPreset"),
            ))
        })?,
    };
    if app.document().is_sheet_frozen(&sheet_id) {
        return Err(ControlCallError::from(EngineError::with_code(
            ErrorCode::Conflict,
            crate::i18n::tr(&app.locale, "tooltip.disabled.sheet_frozen"),
        )));
    }
    let preset_raw = opt_non_empty_str_param(params, &["preset"])?.ok_or_else(|| String::from("missing required `preset` string parameter"))?;
    let preset = FigureCanvasPreset::from_name(preset_raw).ok_or_else(|| format!("unknown canvas preset `{preset_raw}`"))?;
    if let Some(mode_raw) = opt_non_empty_str_param(params, &["resize_mode"])? {
        app.canvas_dialogs.canvas_resize_mode =
            CanvasResizeMode::from_name(mode_raw).ok_or_else(|| format!("unknown canvas resize_mode `{mode_raw}`"))?;
    }
    let is_layout = app.document().layout_sheet(&sheet_id).is_some();
    let intent = app.canvas_dialogs.apply_canvas_preset_intent(&sheet_id, is_layout, preset);
    app.execute_command(&intent.command_id, intent.params)?;
    if let Ok(scene) = app.session().render_sheet_scene(&sheet_id) {
        app.canvas_dialogs.refresh_preflight(&scene);
    }
    Ok(json!({
        "sheet_id": sheet_id.as_str(),
        "preset": format!("{preset:?}"),
        "resize_mode": format!("{:?}", app.canvas_dialogs.canvas_resize_mode),
        "preflight_issues": app.canvas_dialogs.preflight_issues,
    }))
}

pub(super) fn dispatch_ui_canvas_preflight(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let sheet_id = resolve_renderable_sheet_id(app.document(), params)?;
    let scene = app.session().render_sheet_scene(&sheet_id)?;
    app.canvas_dialogs.refresh_preflight(&scene);
    app.egui_views.top_chrome.preflight_popover_open = true;
    app.egui_views.top_chrome.preflight_sheet_id = Some(sheet_id.clone());
    Ok(json!({
        "sheet_id": sheet_id.as_str(),
        "passed": app.canvas_dialogs.preflight_issues.is_empty(),
        "issue_count": app.canvas_dialogs.preflight_issues.len(),
        "issues": app.canvas_dialogs.preflight_issues,
    }))
}

pub(super) fn dispatch_ui_grid_exclude_with_reason(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let explicit = resolve_sheet_id_param(params)?;
    ensure_visible_stage_if_implicit(app, explicit.is_some(), "ui.grid.excludeWithReason")?;
    let doc = app.document();
    if explicit.is_none() && doc.active_sheet_id.as_ref().is_none_or(|id| doc.data_sheet(id).is_none()) {
        return Err(crate::menus::tooltips::command_disabled_reason_for_app(app, "ui.grid.excludeWithReason").into());
    }
    let sheet_id = resolve_target_data_id(doc, params)?;
    let ds = doc.data_sheet(&sheet_id).ok_or_else(|| format!("data sheet `{}` not found", sheet_id.as_str()))?;
    if ds.frozen {
        return Err(crate::menus::tooltips::command_disabled_reason_for_app(app, "ui.grid.excludeWithReason").into());
    }
    if app.grid.active_x_cell_for_sheet(&sheet_id).is_some() {
        // Exclusion notes address Y cells only, so refuse before the analyst types a reason that would be lost.
        return Err("a reason cannot be saved for an X value; use Exclude Cells to exclude it without one".into());
    }
    let mut coords = app.grid.all_selected_coords(ds);
    if coords.is_empty()
        && let Some(active) = app.grid.active_cell_for_sheet(&sheet_id)
        && active.row < ds.archetype.row_count()
        && active.col < ds.archetype.column_count()
    {
        let max_subcol = crate::grid_view::data_set_subcolumn_count(&ds.archetype, active.col).saturating_sub(1);
        coords.push(curvebook_tools::GridCellCoord::new(active.row, active.col, active.subcol.min(max_subcol)));
    }
    let tag_override = opt_non_empty_str_param(params, &["reason_tag"])?.map(str::to_owned);
    let note_override = opt_str_param(params, &["note"])?.map(str::to_owned);
    let should_commit = opt_bool_param(params, &["commit"])? == Some(true);
    if coords.is_empty() && (explicit.is_none() || should_commit) {
        return Err(crate::i18n::tr(&app.locale, "studio.disabled.select_cells_first").into());
    }
    app.canvas_dialogs.open_exclude_with_reason(sheet_id.clone(), coords.clone());
    if let Some(tag) = tag_override {
        app.canvas_dialogs.exclude_with_reason.reason_tag = tag;
    }
    if let Some(note) = note_override {
        app.canvas_dialogs.exclude_with_reason.note = note;
    }
    if should_commit {
        let _ = crate::egui_shell::dialog_actions::commit_active_dialog_action(app, "ok", &Value::Null)?;
        return Ok(json!({
            "committed": true,
            "sheet_id": sheet_id.as_str(),
            "reason_tag": app.canvas_dialogs.exclude_with_reason.reason_tag,
            "count": coords.len(),
        }));
    }
    Ok(json!({ "dialog": "ExcludeWithReason", "sheet_id": sheet_id.as_str(), "coords_count": app.canvas_dialogs.exclude_with_reason.coords.len() }))
}

pub(super) fn dispatch_ui_open_formula_bar(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let explicit = resolve_sheet_id_param(params)?;
    if explicit.is_none() && !host_routing::is_sheet_stage_interactive(app) {
        return Err(crate::menus::tooltips::command_disabled_reason_for_app(app, "ui.table.openFormulaBar").to_owned());
    }
    let doc = app.session.document();
    let ds_id = match explicit {
        Some(id) => id,
        None => host_routing::active_mv_sheet_id(doc)
            .ok_or_else(|| crate::menus::tooltips::command_disabled_reason_for_app(app, "ui.table.openFormulaBar").to_owned())?,
    };
    let ds = doc.data_sheet(&ds_id).ok_or_else(|| format!("data sheet `{}` not found", ds_id.as_str()))?;
    if ds.frozen {
        return Err(crate::menus::tooltips::command_disabled_reason_for_app(app, "ui.table.openFormulaBar").to_owned());
    }
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return Err(format!("formula bar requires a Multiple Variables sheet (`{}` is {:?})", ds_id.as_str(), ds.kind()));
    };

    let req_title = opt_non_empty_str_param(params, &["title"])?;
    let (req_col, req_col_title) = match params.get("column").or_else(|| params.get("col")).filter(|v| !v.is_null()) {
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Err(String::from("`column` must be a non-negative integer or non-empty variable title"));
            }
            (None, Some(trimmed))
        }
        Some(_) => (opt_usize_param(params, &["column", "col"])?, None),
        None => (None, None),
    };
    let effective_title = req_title.or(req_col_title);

    match (req_col, effective_title) {
        (Some(col), maybe_title) if col < mv.variables.len() => {
            app.shell.grid.formula_bar.open_for_column(ds, col, Some(doc));
            if let Some(t) = maybe_title {
                app.shell.grid.formula_bar.target_title = t.to_owned();
                app.shell.grid.formula_bar.target_title_edited = true;
            }
        }
        (Some(col), Some(t)) if col == mv.variables.len() => {
            app.shell.grid.formula_bar.open_for_new_column(ds, t, Some(doc));
        }
        (Some(col), _) => {
            return Err(format!("variable column {col} out of range (sheet has {} variables)", mv.variables.len()));
        }
        (None, Some(t)) => {
            if let Some(col) = mv.find_variable(t) {
                app.shell.grid.formula_bar.open_for_column(ds, col, Some(doc));
            } else {
                app.shell.grid.formula_bar.open_for_new_column(ds, t, Some(doc));
            }
        }
        (None, None) => {
            let fallback_col = app.shell.grid.active_cell_for_sheet(&ds_id).map(|c| c.col).filter(|c| *c < mv.variables.len()).unwrap_or(0);
            if fallback_col < mv.variables.len() {
                app.shell.grid.formula_bar.open_for_column(ds, fallback_col, Some(doc));
            } else {
                return Err(String::from("MultipleVariables sheet has no variables to target"));
            }
        }
    }

    app.shell.focus_widget_id = Some(String::from("formula_bar.input"));
    app.shell.nav.inspector_open = true;
    app.shell.egui_views.trailing_collapsed_rail = false;

    Ok(json!({
        "sheet_id": ds_id.as_str(),
        "active": app.shell.grid.formula_bar.active,
        "target_column": app.shell.grid.formula_bar.target_column,
        "target_title": app.shell.grid.formula_bar.target_title,
        "input": app.shell.grid.formula_bar.input,
        "is_valid": app.shell.grid.formula_bar.is_valid,
        "parse_error": app.shell.grid.formula_bar.parse_error,
    }))
}

fn pick_unique_cluster_column_title(mv: &MultipleVariablesTable, base_title: &str) -> String {
    if mv.find_variable(base_title).is_none() {
        return base_title.to_owned();
    }
    for suffix in 2_usize..=10_000 {
        let candidate = format!("{base_title} ({suffix})");
        if mv.find_variable(&candidate).is_none() {
            return candidate;
        }
    }
    format!("{base_title} ({})", mv.variables.len() + 1)
}

pub(super) fn dispatch_ui_append_cluster_column(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let explicit_id = resolve_sheet_id_param(params)
        .map_err(ControlCallError::from)?
        .or_else(|| opt_non_empty_str_param(params, &["result_sheet_id"]).ok().flatten().and_then(|raw| curvebook_doc::SheetId::try_new(raw).ok()));
    if explicit_id.is_none() && !host_routing::is_sheet_stage_interactive(app) {
        return Ok(json!({ "applied": false, "reason": "stage is covered by an overlay or modal" }));
    }
    let requested_title_opt = opt_non_empty_str_param(params, &["column_title", "title"])?;
    let requested_title = requested_title_opt.unwrap_or("Cluster");
    let (rs_id, source_id, assigned, assigned_count, existing_col, resolved_title, var_count) = {
        let doc = app.session.document();
        let rs_id = match explicit_id {
            Some(id) => id,
            None => match host_routing::active_result_sheet_id(doc) {
                Some(id)
                    if doc
                        .result_sheet(&id)
                        .is_some_and(|rs| matches!(rs.analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::Clustering { .. }))) =>
                {
                    id
                }
                _ => {
                    return Ok(json!({
                        "applied": false,
                        "reason": crate::menus::tooltips::command_disabled_reason_for_app(app, "ui.result.appendClusterColumn"),
                    }));
                }
            },
        };
        let rs = doc.result_sheet(&rs_id).ok_or_else(|| format!("result sheet `{}` not found", rs_id.as_str()))?;
        if !matches!(rs.analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::Clustering { .. })) {
            return Err(EngineError::with_code(ErrorCode::BadInput, format!("result sheet `{}` is not a Cluster analysis", rs_id.as_str())).into());
        }
        let Some(source_id) = rs.analysis.source_sheet_id.clone() else {
            return Err(EngineError::with_code(ErrorCode::BadInput, format!("result sheet `{}` has no source data sheet", rs_id.as_str())).into());
        };
        let ds = doc.data_sheet(&source_id).ok_or_else(|| format!("source data sheet `{}` not found", source_id.as_str()))?;
        if ds.frozen {
            return Err(EngineError::with_code(ErrorCode::Conflict, crate::i18n::tr(&app.locale, "tooltip.disabled.sheet_frozen")).into());
        }
        let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("cluster column append requires a MultipleVariables source table (`{}`)", source_id.as_str()),
            )
            .into());
        };
        let (assigned, assigned_count) = resolve_cluster_assignment_column_labels(rs, mv)?;
        if assigned_count == 0 {
            return Err(EngineError::with_code(ErrorCode::BadInput, "clustering `kmeans-assignments` tab has no cluster assignments").into());
        }
        // Only reuse a column previously created by this command for `(source_id, rs_id)` so a
        // user's own variable titled `"Cluster"` is never silently overwritten (`CB-1885`).
        let tracked_title = app.shell.appended_cluster_columns.get(&(source_id.clone(), rs_id.clone())).cloned();
        let reusable_col = tracked_title.as_deref().and_then(|tracked| {
            let matches_request = requested_title_opt.is_none_or(|req| req.eq_ignore_ascii_case(tracked));
            matches_request.then(|| mv.find_variable(tracked).map(|idx| (idx, tracked.to_owned()))).flatten()
        });
        let (existing_col, resolved_title) = match reusable_col {
            Some((idx, title)) => (Some(idx), title),
            None => (None, pick_unique_cluster_column_title(mv, requested_title)),
        };
        (rs_id, source_id, assigned, assigned_count, existing_col, resolved_title, mv.variables.len())
    };

    let (column, updated_existing) = if let Some(col_idx) = existing_col {
        let edits: Vec<Value> =
            assigned.iter().enumerate().map(|(row, label_opt)| json!({ "row": row, "col": col_idx, "value": label_opt.as_deref() })).collect();
        app.execute_atomic_group(|a| {
            a.execute_command("table.setCells", json!({ "sheet_id": source_id.as_str(), "edits": edits }))?;
            a.execute_command("table.setVariableRole", json!({ "sheet_id": source_id.as_str(), "col": col_idx, "role": "categorical" }))?;
            Ok::<(), EngineError>(())
        })?;
        (col_idx, true)
    } else {
        let target_col = var_count;
        let rows: Vec<Vec<Value>> = assigned.iter().map(|opt| vec![opt.as_ref().map_or(Value::Null, |s| Value::String(s.clone()))]).collect();
        app.execute_atomic_group(|a| {
            a.execute_command("table.paste", json!({ "sheet_id": source_id.as_str(), "mode": "append_columns", "rows": rows }))?;
            a.execute_command("table.setGroupTitles", json!({ "sheet_id": source_id.as_str(), "col": target_col, "title": resolved_title }))?;
            a.execute_command("table.setVariableRole", json!({ "sheet_id": source_id.as_str(), "col": target_col, "role": "categorical" }))?;
            Ok::<(), EngineError>(())
        })?;
        (target_col, false)
    };
    app.shell.appended_cluster_columns.insert((source_id.clone(), rs_id.clone()), resolved_title.clone());
    Ok(json!({
        "result_sheet_id": rs_id.as_str(),
        "source_sheet_id": source_id.as_str(),
        "column": column,
        "title": resolved_title,
        "updated_existing": updated_existing,
        "assigned_rows": assigned_count,
    }))
}

fn parse_source_row_index(cell: Option<&ResultCell>, row_count: usize) -> Option<usize> {
    let one_based = match cell? {
        ResultCell::Integer(n) if *n >= 1 => usize::try_from(*n).ok()?,
        ResultCell::Number { value, .. } if value.is_finite() && *value >= 1.0 => {
            let rounded = value.round();
            if (rounded - *value).abs() <= 1e-6 { rounded as usize } else { return None }
        }
        _ => return None,
    };
    let zero_based = one_based.checked_sub(1)?;
    (zero_based < row_count).then_some(zero_based)
}

fn resolve_cluster_assignment_column_labels(rs: &ResultSheet, mv: &MultipleVariablesTable) -> Result<(Vec<Option<String>>, usize), String> {
    let tab = rs
        .tabs
        .iter()
        .find(|t| t.id == "kmeans-assignments")
        .ok_or_else(|| String::from("Clustering result sheet has no `kmeans-assignments` tab; enable K-means (`k_means_k`) first"))?;
    let row_count = mv.row_count();
    let source_row_col = tab.column_headers.iter().position(|h| h.trim().eq_ignore_ascii_case("source row"));
    let mut assigned = vec![None; row_count];
    let mut assigned_count = 0usize;
    for (k, row) in tab.rows.iter().enumerate() {
        let Some(cluster_label) = format_cluster_assignment_cell(row.first()) else {
            continue;
        };
        let target_row = source_row_col
            .and_then(|c| parse_source_row_index(row.get(c), row_count))
            .or_else(|| map_cluster_row_label_to_mv_row(tab.row_labels.get(k).map(String::as_str), k, mv, &assigned));
        let Some(target_row) = target_row else {
            continue;
        };
        if let Some(slot) = assigned.get_mut(target_row) {
            if slot.is_none() {
                assigned_count += 1;
            }
            *slot = Some(cluster_label);
        }
    }
    Ok((assigned, assigned_count))
}

fn format_cluster_assignment_cell(cell: Option<&ResultCell>) -> Option<String> {
    match cell? {
        ResultCell::Integer(cluster_num) => (*cluster_num >= 1).then(|| format!("Cluster {cluster_num}")),
        ResultCell::Number { value, .. } if value.is_finite() => {
            let cluster_num = (*value).round() as i64;
            (cluster_num >= 1).then(|| format!("Cluster {cluster_num}"))
        }
        ResultCell::Text(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() { None } else { Some(trimmed.to_owned()) }
        }
        _ => None,
    }
}

fn map_cluster_row_label_to_mv_row(
    label: Option<&str>,
    fallback_idx: usize,
    mv: &MultipleVariablesTable,
    assigned: &[Option<String>],
) -> Option<usize> {
    let row_count = mv.row_count();
    let is_unassigned = |idx: usize| idx < row_count && assigned.get(idx).is_some_and(Option::is_none);
    if let Some(lbl) = label.map(str::trim).filter(|s| !s.is_empty()) {
        if is_unassigned(fallback_idx) && mv.row_titles.get(fallback_idx).is_some_and(|t| t.trim() == lbl) {
            return Some(fallback_idx);
        }
        if let Some(pos) = mv.row_titles.iter().enumerate().position(|(idx, t)| is_unassigned(idx) && !t.trim().is_empty() && t.trim() == lbl) {
            return Some(pos);
        }
        if let Some(obs) = lbl.strip_prefix("Obs ").and_then(|s| s.trim().parse::<usize>().ok())
            && obs >= 1
            && obs <= row_count
        {
            return Some(obs - 1);
        }
    }
    if is_unassigned(fallback_idx) { Some(fallback_idx) } else { (fallback_idx < row_count).then_some(fallback_idx) }
}

/// Deprecated compatibility alias for ordinary figure Copy (`edit.copy`), retaining optional
/// `sheet_id` and `dpi` parameters (`PR121-01`).
pub(super) fn dispatch_ui_copy_for_slides(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    require_params_object_or_null(params, "ui.clipboard.copyForSlides")?;
    let explicit = resolve_sheet_id_param(params).map_err(ControlCallError::from)?;
    ensure_visible_stage_if_implicit(app, explicit.is_some(), "ui.clipboard.copyForSlides")?;
    let sheet_id = resolve_renderable_sheet_id(app.document(), params).map_err(ControlCallError::from)?;
    let dpi = opt_u16_bounded_param(params, "dpi", 72, 1200)?.unwrap_or(crate::os_integration::FIGURE_CLIPBOARD_DPI);
    let outcome = crate::interaction::copy_figure_sheet_bundle_dpi(app, &sheet_id, dpi).map_err(ControlCallError::from)?;
    let mut payload = outcome.command_result.unwrap_or_else(|| json!({ "sheet_id": sheet_id.as_str(), "dpi": dpi }));
    if let Some(obj) = payload.as_object_mut() {
        obj.insert(String::from("deprecated_alias_for"), json!("edit.copy"));
    }
    Ok(payload)
}

pub(crate) fn dispatch_ui_table_clear(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let explicit_sheet = resolve_sheet_id_param(params)?;
    if explicit_sheet.is_none() && !host_routing::is_sheet_stage_interactive(app) {
        return Ok(json!({ "applied": false, "reason": "stage is covered by an overlay or modal" }));
    }
    let ds_id = {
        let doc = app.document();
        match explicit_sheet {
            Some(id) => id,
            None => match doc.active_sheet_id.clone().filter(|id| doc.data_sheet(id).is_some()) {
                Some(id) => id,
                None => return Ok(json!({ "applied": false, "reason": "select a data table first" })),
            },
        }
    };
    if let Some(obj) = params.as_object()
        && obj.keys().any(|k| !matches!(k.as_str(), "sheet_id" | "sheetId"))
    {
        let mut m = obj.clone();
        m.remove("sheetId");
        m.entry("sheet_id").or_insert_with(|| json!(ds_id.as_str()));
        let out = app.execute_command("table.clearCells", Value::Object(m)).map_err(|e| e.message().to_owned())?;
        return Ok(out.payload);
    }
    let (x_clear_plan, selection) = {
        let doc = app.document();
        let Some(ds) = doc.data_sheet(&ds_id) else {
            return Err(format!("data sheet `{}` not found", ds_id.as_str()));
        };
        if ds.frozen {
            return Ok(json!({ "applied": false, "reason": "sheet is frozen (read-only)" }));
        }
        if let Some(((ar, asub), (xr, xsub))) = app.grid.active_x_range_for_sheet(&ds.id) {
            if crate::egui_shell::data_grid::is_x_column_readonly(ds) {
                return Ok(json!({ "applied": false, "reason": "X/Time column is read-only" }));
            }
            let row_count = ds.archetype.row_count();
            if row_count == 0 {
                return Ok(json!({ "applied": false, "reason": "no grid cells selected to clear" }));
            }
            let max_row = row_count - 1;
            let r0 = ar.min(xr).min(max_row);
            let r1 = ar.max(xr).min(max_row);
            let mut rows: Vec<usize> = app.grid.selected_rows_for_sheet(&ds.id).iter().copied().filter(|&r| r <= max_row).collect();
            rows.extend(r0..=r1);
            rows.sort_unstable();
            rows.dedup();
            let subcols: Vec<usize> = (asub.min(xsub)..=asub.max(xsub)).collect();
            (Some((subcols, rows)), None)
        } else {
            let Some(selection) = crate::egui_shell::data_grid::resolve_grid_selection(app, ds) else {
                return Ok(json!({ "applied": false, "reason": "no grid cells selected to clear" }));
            };
            (None, Some(selection))
        }
    };
    if let Some((subcols, rows)) = x_clear_plan {
        let is_contiguous = rows.len() > 1 && rows.windows(2).all(|w| w[1] == w[0] + 1);
        if subcols.len() == 1 && rows.len() == 1 {
            let out = app
                .execute_command("table.setXCells", json!({ "sheet_id": ds_id.as_str(), "row": rows[0], "subcol": subcols[0], "value": Value::Null }))
                .map_err(|e| e.message().to_owned())?;
            return Ok(out.payload);
        }
        if subcols.len() == 1 && is_contiguous {
            let null_values = vec![Value::Null; rows.len()];
            let out = app
                .execute_command(
                    "table.setXCells",
                    json!({ "sheet_id": ds_id.as_str(), "start_row": rows[0], "subcol": subcols[0], "values": null_values }),
                )
                .map_err(|e| e.message().to_owned())?;
            return Ok(out.payload);
        }
        let last = app
            .execute_atomic_group(|app| {
                let mut last: Option<curvebook_engine::CommandOutcome> = None;
                for &xs in &subcols {
                    if is_contiguous {
                        let null_values = vec![Value::Null; rows.len()];
                        let out = app.execute_command(
                            "table.setXCells",
                            json!({ "sheet_id": ds_id.as_str(), "start_row": rows[0], "subcol": xs, "values": null_values }),
                        )?;
                        last = Some(out);
                    } else {
                        for &row in &rows {
                            let out = app.execute_command(
                                "table.setXCells",
                                json!({ "sheet_id": ds_id.as_str(), "row": row, "subcol": xs, "value": Value::Null }),
                            )?;
                            last = Some(out);
                        }
                    }
                }
                Ok::<_, curvebook_engine::EngineError>(last)
            })
            .map_err(|e| e.message().to_owned())?;
        return Ok(last.map(|o| o.payload).unwrap_or_else(|| json!({ "applied": false, "reason": "no grid cells selected to clear" })));
    }
    let Some(selection) = selection else {
        return Ok(json!({ "applied": false, "reason": "no grid cells selected to clear" }));
    };
    match selection {
        crate::egui_shell::data_grid::ResolvedGridSelection::Discontiguous(coords) => {
            let cells: Vec<Value> = coords.iter().map(|c| json!({ "row": c.row, "col": c.col, "subcol": c.subcol })).collect();
            let out =
                app.execute_command("table.clearCells", json!({ "sheet_id": ds_id.as_str(), "cells": cells })).map_err(|e| e.message().to_owned())?;
            Ok(out.payload)
        }
        crate::egui_shell::data_grid::ResolvedGridSelection::Ranges(ranges) => match ranges.as_slice() {
            [] => Ok(json!({ "applied": false, "reason": "no grid cells selected to clear" })),
            [single] => {
                let out = app
                    .execute_command("table.clearCells", json!({ "sheet_id": ds_id.as_str(), "range": single }))
                    .map_err(|e| e.message().to_owned())?;
                Ok(out.payload)
            }
            many => {
                let last = app
                    .execute_atomic_group(|app| {
                        let mut last: Option<curvebook_engine::CommandOutcome> = None;
                        for range in many {
                            let out = app.execute_command("table.clearCells", json!({ "sheet_id": ds_id.as_str(), "range": range }))?;
                            last = Some(out);
                        }
                        Ok::<_, curvebook_engine::EngineError>(last)
                    })
                    .map_err(|e| e.message().to_owned())?;
                Ok(last.map(|o| o.payload).unwrap_or_else(|| json!({ "applied": false, "reason": "no grid cells selected to clear" })))
            }
        },
    }
}

pub(super) fn dispatch_ui_info_create(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let mut payload = match params {
        Value::Object(map) => map.clone(),
        Value::Null => serde_json::Map::new(),
        _ => return Err(String::from("`ui.info.create` params must be a JSON object")),
    };
    if !payload.contains_key("linked_data_sheet_id")
        && let Some(default_obj) = crate::control_io::host_routing::default_info_create_params(app.document()).as_object()
        && let Some(ds_id) = default_obj.get("linked_data_sheet_id")
    {
        payload.insert(String::from("linked_data_sheet_id"), ds_id.clone());
    }
    let out = app.execute_command("info.create", Value::Object(payload)).map_err(|e| e.message().to_owned())?;
    Ok(out.payload)
}

pub(super) fn dispatch_ui_info_remove_constant(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let explicit_sheet = resolve_sheet_id_param(params)?;
    let explicit_name = opt_non_empty_str_param(params, &["name"])?;
    if explicit_sheet.is_none() && !host_routing::is_sheet_stage_interactive(app) {
        return Ok(json!({ "applied": false, "reason": "stage is covered by an overlay or modal" }));
    }
    let use_secondary =
        app.split.enabled && app.egui_views.center_stage.focused_split_pane == crate::egui_shell::center_stage::SplitPaneSlot::Secondary;
    let (info_id, name) = {
        let doc = app.session.document();
        let info_id = match explicit_sheet {
            Some(id) => id,
            None => {
                let focused = if use_secondary {
                    app.split.focused_pane_sheet(doc, true).or_else(|| doc.active_sheet_id.clone())
                } else {
                    doc.active_sheet_id.clone()
                };
                match focused.filter(|id| doc.info_sheet(id).is_some()) {
                    Some(id) => id,
                    None => return Ok(json!({ "applied": false, "reason": "select an Info sheet with a constant first" })),
                }
            }
        };
        let Some(info) = doc.info_sheet(&info_id) else {
            return Err(format!("info sheet `{}` not found", info_id.as_str()));
        };
        let name = match explicit_name {
            Some(n) => n.to_owned(),
            None => {
                let focused_view =
                    if use_secondary { &app.shell.egui_views.center_stage.secondary_info_view } else { &app.shell.egui_views.info_view };
                // F26a / F26b: require a visibly selected valid constant row on the focused Info pane.
                let Some(selected) = focused_view.selected_row_for_sheet(&info_id).and_then(|r| info.constants.get(r)) else {
                    return Ok(json!({ "applied": false, "reason": "select a constant row on Info sheet first" }));
                };
                selected.name.clone()
            }
        };
        (info_id, name)
    };
    let out =
        app.execute_command("info.removeConstant", json!({ "sheet_id": info_id.as_str(), "name": name })).map_err(|e| e.message().to_owned())?;
    if use_secondary {
        app.egui_views.center_stage.secondary_info_view.clear_selection();
    } else {
        app.egui_views.info_view.clear_selection();
    }
    Ok(out.payload)
}

pub(super) fn dispatch_ui_compact_letter_display(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let explicit_enabled = opt_bool_param(params, &["enabled"]).map_err(|m| bad_input_pointer_err("/enabled", m))?;
    let explicit_result_id = opt_non_empty_str_param(params, &["result_sheet_id"]).map_err(|m| bad_input_pointer_err("/result_sheet_id", m))?;
    if explicit_enabled == Some(false) && explicit_result_id.is_some() {
        return Err(bad_input_pointer_err(
            "/result_sheet_id",
            "ui.graph.compactLetterDisplay cannot specify `result_sheet_id` when `enabled: false`",
        )
        .into());
    }
    let explicit_sheet = resolve_sheet_id_param(params)?;
    let has_explicit = explicit_sheet.is_some();
    if !has_explicit && !host_routing::is_sheet_stage_interactive(app) {
        return Ok(json!({ "applied": false, "reason": "stage is covered by an overlay or modal" }));
    }
    let (graph_id, desired, result_id) = {
        let doc = app.session.document();
        let Some(graph_id) = explicit_sheet.or_else(|| host_routing::active_graph_sheet_id(doc).filter(|id| !doc.is_sheet_frozen(id))) else {
            return Ok(json!({
                "applied": false,
                "reason": crate::menus::tooltips::command_disabled_reason_for_app(app, "ui.graph.compactLetterDisplay"),
            }));
        };
        let Some(gs) = doc.graph_sheet(&graph_id) else {
            return Err(format!("graph sheet `{}` not found", graph_id.as_str()).into());
        };
        let is_cat_graph = matches!(
            gs.spec.kind,
            curvebook_doc::GraphKind::Column | curvebook_doc::GraphKind::Grouped | curvebook_doc::GraphKind::MultipleVariables
        );
        if !is_cat_graph && !has_explicit {
            return Ok(json!({ "applied": false, "reason": "select a categorical graph (Column or Grouped) for Compact Letter Display" }));
        }
        let currently_enabled = gs.spec.compact_letter_display.is_some();
        let desired = explicit_enabled.unwrap_or(!currently_enabled);
        let result_id = if !desired {
            None
        } else {
            match explicit_result_id {
                Some(id) => Some(id.to_owned()),
                None => gs.spec.compact_letter_display.as_ref().map(|c| c.result_sheet_id.as_str().to_owned()).or_else(|| {
                    doc.result_sheets
                        .iter()
                        .find(|rs| {
                            rs.analysis.source_sheet_id.as_ref() == Some(&gs.spec.primary_source_sheet_id)
                                && matches!(
                                    rs.analysis.kind,
                                    curvebook_doc::AnalysisKind::OneWayAnova(_) | curvebook_doc::AnalysisKind::FactorialAnova(_)
                                )
                        })
                        .map(|rs| rs.id.as_str().to_owned())
                }),
            }
        };
        (graph_id, desired, result_id)
    };
    if !desired {
        let out = app.execute_command("graph.setCompactLetterDisplay", json!({ "sheet_id": graph_id.as_str(), "enabled": false }))?;
        return Ok(out.payload);
    }
    if let Some(res_id) = result_id {
        let out = app.execute_command(
            "graph.setCompactLetterDisplay",
            json!({
                "sheet_id": graph_id.as_str(),
                "enabled": true,
                "result_sheet_id": res_id,
                "pairwise_display_mode": "compact_letter_display_only",
            }),
        )?;
        Ok(out.payload)
    } else if !has_explicit {
        app.shell.canvas_dialogs.open_pairwise_comparisons(app.session.document(), &graph_id);
        Ok(json!({ "dialog": "PairwiseComparisons", "graph_sheet_id": graph_id.as_str(), "opened_for_cld": true }))
    } else {
        Err(ControlCallError::from("no compatible ANOVA result sheet found for compact letter display"))
    }
}

pub(super) fn dispatch_ui_layout_order(app: &mut UiApp, params: &Value, action: &'static str) -> Result<Value, ControlCallError> {
    let explicit_panel_index = opt_usize_param(params, &["panel_index"]).map_err(|m| bad_input_pointer_err("/panel_index", m))?;
    let explicit_sheet = resolve_sheet_id_param(params)?;
    let has_explicit_sheet = explicit_sheet.is_some();
    if !has_explicit_sheet && !host_routing::is_sheet_stage_interactive(app) {
        return Ok(json!({ "applied": false, "reason": "stage is covered by an overlay or modal" }));
    }
    let (layout_id, items_len, panel_index) = {
        let layout_id = if let Some(id) = explicit_sheet {
            if app.document().layout_sheet(&id).is_none() {
                return Err(format!("layout sheet `{}` not found", id.as_str()).into());
            }
            id
        } else {
            let (focused_sheet, _) = crate::egui_shell::canvas_view::focused_pane_sheet_and_slot(app);
            match focused_sheet.filter(|id| app.document().layout_sheet(id).is_some()) {
                Some(id) => id,
                None => return Ok(json!({ "applied": false, "reason": "focus a layout sheet first" })),
            }
        };
        let Some(ls) = app.document().layout_sheet(&layout_id) else {
            return Err(format!("layout sheet `{}` not found", layout_id.as_str()).into());
        };
        let items_len = ls.spec.items.len();
        if items_len < 2 && !has_explicit_sheet {
            return Ok(json!({ "applied": false, "reason": "layout requires at least 2 items to change stacking order" }));
        }
        let selected_panel_index = {
            let (_, is_secondary) = crate::egui_shell::canvas_view::focused_pane_sheet_and_slot(app);
            let focused_view = if is_secondary { &app.egui_views.center_stage.secondary_canvas_view } else { &app.egui_views.canvas_view };
            focused_view.selection_for_sheet(Some(&layout_id)).0
        };
        let Some(panel_index) = explicit_panel_index.or(selected_panel_index) else {
            return Ok(json!({ "applied": false, "reason": "select a layout item first" }));
        };
        if panel_index >= items_len {
            return if has_explicit_sheet || explicit_panel_index.is_some() {
                Err(bad_input_pointer_err("/panel_index", format!("panel_index {panel_index} out of bounds")).into())
            } else {
                Ok(json!({ "applied": false, "reason": "select a layout item first" }))
            };
        }
        (layout_id, items_len, panel_index)
    };
    let _ = items_len;
    let out = app.execute_command("layout.reorderPanel", json!({ "sheet_id": layout_id.as_str(), "panel_index": panel_index, "action": action }))?;
    if let Some(old_index) = out.payload.get("old_index").and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok())
        && let Some(new_index) = out.payload.get("new_index").and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok())
    {
        app.egui_views.canvas_view.on_layout_panel_reordered(&layout_id, old_index, new_index);
        app.egui_views.center_stage.secondary_canvas_view.on_layout_panel_reordered(&layout_id, old_index, new_index);
    }
    Ok(out.payload)
}

pub(super) fn dispatch_ui_graph_go_to_source_data(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let has_explicit = resolve_sheet_id_param(params)?.is_some();
    let src = {
        let doc = app.session.document();
        let graph_id = match resolve_target_graph_id(doc, params) {
            Ok(id) => id,
            Err(msg) => {
                if has_explicit {
                    return Err(msg);
                }
                return Ok(json!({ "applied": false, "reason": msg }));
            }
        };
        let Some(gs) = doc.graph_sheet(&graph_id) else {
            return Err(format!("graph sheet `{}` not found", graph_id.as_str()));
        };
        let source_id = std::iter::once(&gs.spec.primary_source_sheet_id)
            .chain(gs.spec.series.iter().map(|s| &s.source_sheet_id))
            .find(|sid| doc.data_sheet(sid).is_some() || doc.result_sheet(sid).is_some())
            .cloned();
        let Some(src) = source_id else {
            return Ok(json!({ "applied": false, "reason": "graph has no existing source sheet" }));
        };
        src
    };
    let out = app.execute_command("sheet.select", json!({ "sheet_id": src.as_str() })).map_err(|e| e.message().to_owned())?;
    Ok(out.payload)
}

pub(super) fn dispatch_ui_graph_link_constant_open(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.session.document();
    let explicit = resolve_sheet_id_param(params)?;
    let target_id = match explicit {
        Some(id) => {
            if doc.graph_sheet(&id).is_none() && doc.layout_sheet(&id).is_none() {
                return Err(format!("sheet `{}` is neither a graph nor a layout", id.as_str()));
            }
            id
        }
        None => match doc
            .active_sheet_id
            .clone()
            .filter(|id| doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some())
            .or_else(|| doc.graph_sheets.first().map(|g| g.id.clone()))
            .or_else(|| doc.layout_sheets.first().map(|l| l.id.clone()))
        {
            Some(id) => id,
            None => return Ok(json!({ "applied": false, "reason": "no graph or layout sheet available" })),
        },
    };
    app.shell.canvas_dialogs.open_hook_picker_with_locale(doc, &target_id, None, &app.shell.locale_preset);
    Ok(json!({ "dialog": "ConstantHookPicker", "target_sheet_id": target_id.as_str() }))
}

pub(super) fn dispatch_ui_copy_graph_style(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let has_explicit = resolve_sheet_id_param(params)?.is_some();
    let (graph_id, snapshot) = {
        let doc = app.session.document();
        let graph_id = match resolve_target_graph_id(doc, params) {
            Ok(id) => id,
            Err(msg) => {
                if has_explicit {
                    return Err(msg);
                }
                return Ok(json!({ "copied": false, "reason": msg }));
            }
        };
        let Some(gs) = doc.graph_sheet(&graph_id) else {
            return Err(format!("graph sheet `{}` not found", graph_id.as_str()));
        };
        (graph_id, gs.spec.extract_style())
    };
    let palette = snapshot.palette;
    let frame_preset = snapshot.frame_preset;
    app.copied_graph_style = Some(snapshot);
    Ok(json!({
        "copied": true,
        "sheet_id": graph_id.as_str(),
        "palette": palette,
        "frame_preset": frame_preset,
    }))
}

pub(super) fn dispatch_ui_paste_graph_style(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let Some(snapshot) = app.copied_graph_style.clone() else {
        return Ok(json!({ "applied": false, "reason": "copy a graph style first" }));
    };
    let explicit_sheet = resolve_sheet_id_param(params)?;
    let has_explicit = explicit_sheet.is_some();
    if !has_explicit && !host_routing::is_sheet_stage_interactive(app) {
        return Ok(json!({ "applied": false, "reason": "stage is covered by an overlay or modal" }));
    }
    let graph_id = {
        let doc = app.session.document();
        match explicit_sheet {
            Some(id) => {
                if doc.graph_sheet(&id).is_none() {
                    return Err(format!("graph sheet `{}` not found", id.as_str()));
                }
                id
            }
            None => match host_routing::active_graph_sheet_id(doc).filter(|id| !doc.is_sheet_frozen(id)) {
                Some(id) => id,
                None => {
                    return Ok(json!({
                        "applied": false,
                        "reason": crate::menus::tooltips::command_disabled_reason_for_app(app, "edit.pasteGraphStyle"),
                    }));
                }
            },
        }
    };
    let style_val = serde_json::to_value(&snapshot).map_err(|e| format!("failed to serialize copied graph style: {e}"))?;
    let out =
        app.execute_command("graph.applyStyle", json!({ "sheet_id": graph_id.as_str(), "style": style_val })).map_err(|e| e.message().to_owned())?;
    Ok(out.payload)
}

pub(super) fn dispatch_ui_layout_distribute(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let explicit_sheet = resolve_sheet_id_param(params)?;
    if explicit_sheet.is_none() && !host_routing::is_sheet_stage_interactive(app) {
        return Ok(json!({ "applied": false, "reason": "stage is covered by an overlay or modal" }));
    }
    let layout_id = if let Some(id) = explicit_sheet {
        if app.document().layout_sheet(&id).is_none() {
            return Err(format!("layout sheet `{}` not found", id.as_str()));
        }
        id
    } else {
        let (focused_sheet, _) = crate::egui_shell::canvas_view::focused_pane_sheet_and_slot(app);
        match focused_sheet.filter(|id| app.document().layout_sheet(id).is_some() && !app.document().is_sheet_frozen(id)).or_else(|| {
            app.document().active_sheet_id.clone().filter(|id| app.document().layout_sheet(id).is_some() && !app.document().is_sheet_frozen(id))
        }) {
            Some(id) => id,
            None => return Ok(json!({ "applied": false, "reason": "focus a layout sheet first" })),
        }
    };

    let axis = opt_non_empty_str_param(params, &["axis"])?.unwrap_or("horizontal");
    let mut payload = serde_json::Map::new();
    payload.insert(String::from("sheet_id"), json!(layout_id.as_str()));
    payload.insert(String::from("axis"), json!(axis));
    if let Some(mode) = opt_non_empty_str_param(params, &["mode"])? {
        payload.insert(String::from("mode"), json!(mode));
    }
    if let Some(gap_val) = params.get("gap_pt")
        && !gap_val.is_null()
    {
        payload.insert(String::from("gap_pt"), gap_val.clone());
    }
    if let Some(indices_val) = params.get("panel_indices")
        && !indices_val.is_null()
    {
        payload.insert(String::from("panel_indices"), indices_val.clone());
    }

    let out = app.execute_command("layout.distribute", Value::Object(payload)).map_err(|e| e.message().to_owned())?;
    Ok(out.payload)
}

fn resolve_active_or_explicit_data_sheet_for_select(
    app: &UiApp,
    params: &Value,
    command_id: &str,
) -> Result<curvebook_doc::DataSheet, ControlCallError> {
    let explicit = resolve_sheet_id_param(params)?;
    ensure_visible_stage_if_implicit(app, explicit.is_some(), command_id)?;
    let doc = app.document();
    let sheet_id = match explicit {
        Some(id) => id,
        None => doc.active_sheet_id.clone().filter(|id| doc.data_sheet(id).is_some()).ok_or_else(|| {
            ControlCallError::from(EngineError::with_code(
                ErrorCode::Conflict,
                crate::menus::tooltips::command_disabled_reason_for_app(app, command_id),
            ))
        })?,
    };
    doc.data_sheet(&sheet_id)
        .cloned()
        .ok_or_else(|| ControlCallError::from(EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", sheet_id.as_str()))))
}

pub(super) fn dispatch_ui_select_all(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let ds = resolve_active_or_explicit_data_sheet_for_select(app, params, "ui.select.all")?;
    let selected_count = app.grid.select_all_data_cells(&ds);
    if selected_count == 0 {
        return Err(ControlCallError::from(EngineError::with_code(
            ErrorCode::Conflict,
            crate::menus::tooltips::command_disabled_reason_for_app(app, "ui.select.all"),
        )));
    }
    app.nav.active_pane = crate::workspace_nav::ActiveWorkspacePane::MainCanvasOrGrid;
    app.focus_widget_id = Some(String::from("grid.cell.0.0.0"));
    app.sync_brush_from_grid_selection(&ds.id);
    Ok(json!({
        "sheet_id": ds.id.as_str(),
        "selected_count": selected_count,
        "rows": ds.archetype.row_count(),
        "cols": ds.archetype.column_count(),
    }))
}

pub(super) fn dispatch_ui_select_row(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let ds = resolve_active_or_explicit_data_sheet_for_select(app, params, "ui.select.row")?;
    let row_override = opt_usize_param(params, &["row"])?;
    let Some(row) = app.grid.select_active_row(&ds, row_override) else {
        return Err(ControlCallError::from(EngineError::with_code(
            ErrorCode::Conflict,
            crate::menus::tooltips::command_disabled_reason_for_app(app, "ui.select.row"),
        )));
    };
    app.nav.active_pane = crate::workspace_nav::ActiveWorkspacePane::MainCanvasOrGrid;
    app.focus_widget_id = Some(format!("grid.cell.{row}.0.0"));
    app.sync_brush_from_grid_selection(&ds.id);
    Ok(json!({ "sheet_id": ds.id.as_str(), "row": row }))
}

pub(super) fn dispatch_ui_select_column(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let ds = resolve_active_or_explicit_data_sheet_for_select(app, params, "ui.select.column")?;
    let col_override = opt_usize_param(params, &["col", "column"])?;
    let subcol_override = opt_usize_param(params, &["subcol"])?;
    let Some(outcome) = app.grid.select_active_column(&ds, col_override, subcol_override) else {
        return Err(ControlCallError::from(EngineError::with_code(
            ErrorCode::Conflict,
            crate::menus::tooltips::command_disabled_reason_for_app(app, "ui.select.column"),
        )));
    };
    app.nav.active_pane = crate::workspace_nav::ActiveWorkspacePane::MainCanvasOrGrid;
    match outcome {
        crate::grid_view::SelectColumnOutcome::DataColumn { col, subcol, row_count } => {
            app.focus_widget_id = Some(format!("grid.cell.0.{col}.{subcol}"));
            app.sync_brush_from_grid_selection(&ds.id);
            Ok(json!({ "sheet_id": ds.id.as_str(), "col": col, "subcol": subcol, "rows": row_count }))
        }
        crate::grid_view::SelectColumnOutcome::XColumn { subcol_start, subcol_end, row_count } => {
            app.focus_widget_id = Some(format!("grid.xcell.0.{subcol_start}"));
            Ok(json!({ "sheet_id": ds.id.as_str(), "x_column": true, "subcol_start": subcol_start, "subcol_end": subcol_end, "rows": row_count }))
        }
    }
}

pub(super) fn dispatch_ui_select_x_column(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let ds = resolve_active_or_explicit_data_sheet_for_select(app, params, "ui.select.xColumn")?;
    let Some((subcol_start, subcol_end, row_count)) = app.grid.select_x_column(&ds) else {
        let reason = if !matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_)) {
            crate::i18n::tr(&app.locale, "tooltip.disabled.need_xy_or_survival")
        } else {
            crate::i18n::tr(&app.locale, "tooltip.disabled.table_empty")
        };
        return Err(ControlCallError::from(EngineError::with_code(ErrorCode::Conflict, reason)));
    };
    app.nav.active_pane = crate::workspace_nav::ActiveWorkspacePane::MainCanvasOrGrid;
    app.focus_widget_id = Some(format!("grid.xcell.0.{subcol_start}"));
    Ok(json!({
        "sheet_id": ds.id.as_str(),
        "x_column": true,
        "subcol_start": subcol_start,
        "subcol_end": subcol_end,
        "rows": row_count,
    }))
}

pub(super) fn dispatch_ui_select_excluded_cells(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let ds = resolve_active_or_explicit_data_sheet_for_select(app, params, "ui.select.excludedCells")?;
    match app.grid.select_excluded_cells(&ds) {
        crate::grid_view::SelectExcludedOutcome::None => Err(ControlCallError::from(EngineError::with_code(
            ErrorCode::Conflict,
            crate::i18n::tr(&app.locale, "tooltip.disabled.no_excluded_cells"),
        ))),
        crate::grid_view::SelectExcludedOutcome::DataCells { selected_count, first } => {
            app.nav.active_pane = crate::workspace_nav::ActiveWorkspacePane::MainCanvasOrGrid;
            app.focus_widget_id = Some(format!("grid.cell.{}.{}.{}", first.row, first.col, first.subcol));
            if app.split.enabled && app.egui_views.center_stage.focused_split_pane == crate::egui_shell::center_stage::SplitPaneSlot::Secondary {
                app.egui_views.center_stage.secondary_column_grid.scroll_to_cell(first.row, first.col, first.subcol);
            } else {
                app.egui_views.column_grid.scroll_to_cell(first.row, first.col, first.subcol);
            }
            app.sync_brush_from_grid_selection(&ds.id);
            Ok(json!({ "sheet_id": ds.id.as_str(), "selected_count": selected_count, "x_only": false }))
        }
        crate::grid_view::SelectExcludedOutcome::XCells { row_start, row_end, subcol, selected_count } => {
            app.nav.active_pane = crate::workspace_nav::ActiveWorkspacePane::MainCanvasOrGrid;
            app.focus_widget_id = Some(format!("grid.xcell.{row_start}.{subcol}"));
            Ok(json!({
                "sheet_id": ds.id.as_str(),
                "selected_count": selected_count,
                "x_only": true,
                "row_start": row_start,
                "row_end": row_end,
                "subcol": subcol,
            }))
        }
    }
}

#[cfg(test)]
#[path = "table_and_graph_tests.rs"]
mod tests;
