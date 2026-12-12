//! Grid, workspace, and canvas clipboard copy/cut/paste intent executors.

use curvebook_doc::{ErrorCode, SheetId};
use curvebook_engine::EngineError;

use crate::UiApp;
use crate::egui_shell::intents::UiIntentOutcome;

fn build_canvas_paste_bounds(anchor_pt: Option<[f64; 2]>, w: f64, h: f64) -> Option<Vec<f64>> {
    anchor_pt.map(|[x, y]| vec![x.max(4.0), y.max(4.0), w, h])
}

pub(super) fn execute_paste_image_from_clipboard(
    app: &mut UiApp,
    target_sheet_id: &SheetId,
    anchor_pt: Option<[f64; 2]>,
) -> Result<UiIntentOutcome, EngineError> {
    let img_bytes = app
        .read_clipboard_image()
        .map_err(|msg| EngineError::with_code(ErrorCode::Conflict, msg))?
        .or_else(|| app.interaction.last_clipboard_image_png.clone());
    let Some(bytes) = img_bytes else {
        return Err(EngineError::with_code(ErrorCode::Conflict, "No PNG, JPEG, or TIFF image found on clipboard"));
    };
    let mut params = serde_json::Map::new();
    params.insert(String::from("target_sheet_id"), serde_json::json!(target_sheet_id.as_str()));
    params.insert(String::from("bytes_base64"), serde_json::json!(curvebook_platform::base64::encode(&bytes)));
    if let Some(bounds) = build_canvas_paste_bounds(anchor_pt, 160.0, 120.0) {
        params.insert(String::from("bounds_pt"), serde_json::json!(bounds));
    }
    let outcome = app.execute_command("edit.pasteImage", serde_json::Value::Object(params))?;
    app.interaction.last_clipboard_image_png = Some(bytes);
    app.sync_views();
    Ok(UiIntentOutcome::Engine { command_id: String::from("edit.pasteImage"), outcome })
}

pub(super) fn execute_canvas_paste(app: &mut UiApp, target_sheet_id: &SheetId, anchor_pt: Option<[f64; 2]>) -> Result<UiIntentOutcome, EngineError> {
    if let Ok(Some(bytes)) = app.read_clipboard_image() {
        app.interaction.last_clipboard_image_png = Some(bytes);
        return execute_paste_image_from_clipboard(app, target_sheet_id, anchor_pt);
    }
    if let Some(copied) = app.interaction.last_copied_result_table.clone() {
        if copied.has_unselected_cells {
            return Err(EngineError::with_code(ErrorCode::Conflict, app.tr("r13.canvas.paste_table_contiguous")));
        }
        let mut params = serde_json::Map::new();
        params.insert(String::from("source_sheet_id"), serde_json::json!(copied.source_sheet_id.as_str()));
        params.insert(String::from("target_sheet_id"), serde_json::json!(target_sheet_id.as_str()));
        if let Some(tab_id) = copied.tab_id {
            params.insert(String::from("tab_id"), serde_json::json!(tab_id));
        }
        if let Some(rows) = copied.selected_rows {
            params.insert(String::from("selected_rows"), serde_json::json!(rows));
        }
        if let Some(cols) = copied.selected_cols {
            params.insert(String::from("selected_cols"), serde_json::json!(cols));
        }
        if let Some(bounds) = build_canvas_paste_bounds(anchor_pt, 180.0, 90.0) {
            params.insert(String::from("bounds_pt"), serde_json::json!(bounds));
        }
        let outcome = app.execute_command("edit.pasteResultTable", serde_json::Value::Object(params))?;
        app.sync_views();
        return Ok(UiIntentOutcome::Engine { command_id: String::from("edit.pasteResultTable"), outcome });
    }
    if app.interaction.last_clipboard_image_png.is_some() {
        return execute_paste_image_from_clipboard(app, target_sheet_id, anchor_pt);
    }
    Ok(UiIntentOutcome::ShellUpdated)
}

pub(super) fn execute_workspace_copy(app: &mut UiApp, dpi: u16) -> Result<UiIntentOutcome, EngineError> {
    if let Some(rs_id) = crate::interaction::resolve_result_sheet_for_shortcut(app, false) {
        let outcome = crate::dialogs_canvas::copy_result_table_to_clipboard(app, rs_id.as_str(), false);
        if outcome.handled {
            return Ok(UiIntentOutcome::Ui {
                command_id: outcome.command_id.unwrap_or_else(|| String::from("results.copy_selection")),
                result: outcome.command_result,
            });
        }
    }
    if !app.egui_views.launcher_open
        && !app.nav.welcome.open
        && !app.nav.gallery.open
        && let Some(fig_id) = crate::interaction::resolve_figure_sheet_for_shortcut(app)
    {
        let outcome =
            crate::interaction::copy_figure_sheet_bundle_dpi(app, &fig_id, dpi).map_err(|msg| EngineError::with_code(ErrorCode::Conflict, msg))?;
        return Ok(UiIntentOutcome::Ui { command_id: outcome.command_id.unwrap_or(outcome.action), result: outcome.command_result });
    }
    if app.session.document().active_sheet_id.as_ref().is_some_and(|id| app.session.document().data_sheet(id).is_some()) {
        return execute_grid_clipboard_copy(app, false);
    }
    Ok(UiIntentOutcome::ShellUpdated)
}

pub(super) fn execute_grid_clipboard_copy(app: &mut UiApp, cut: bool) -> Result<UiIntentOutcome, EngineError> {
    let x_target = {
        let doc = app.session.document();
        doc.active_sheet_id.as_ref().and_then(|ds_id| {
            let ds = doc.data_sheet(ds_id)?;
            if app.grid.active_cell_for_sheet(ds_id).is_none()
                && let Some((xr, xs)) = app.grid.active_x_cell_for_sheet(ds_id)
            {
                let mut tsv = String::new();
                if let Some(cell) = ds.archetype.x_or_time_cell(xr, xs) {
                    match &cell.value {
                        curvebook_doc::CellValue::Empty => {}
                        curvebook_doc::CellValue::Number(v) if v.is_finite() => {
                            let normalized = if *v == 0.0 { 0.0 } else { *v };
                            let s = format!("{normalized}");
                            if app.locale_preset.decimal_separator == ',' {
                                tsv.push_str(&s.replace('.', ","));
                            } else {
                                tsv.push_str(&s);
                            }
                        }
                        curvebook_doc::CellValue::Number(_) => {}
                        curvebook_doc::CellValue::Text(s) => tsv.push_str(s),
                    }
                }
                let readonly = crate::egui_shell::data_grid::shortcuts::is_x_column_readonly(ds);
                Some((ds_id.clone(), xr, xs, tsv, readonly))
            } else {
                None
            }
        })
    };
    if let Some((ds_id, xr, xs, tsv, readonly)) = x_target {
        app.interaction.last_clipboard_text = Some(tsv.clone());
        if let Err(err) = app.write_clipboard_text(&tsv) {
            let detail =
                if cut { format!("OS clipboard cut failed ({err}); cells were not cleared.") } else { format!("OS clipboard copy failed ({err}).") };
            return Err(EngineError::with_code(ErrorCode::IoError, detail)
                .with_remediation("Retry the clipboard operation or check OS clipboard permissions."));
        }
        if cut && !readonly {
            let outcome = app.execute_session_ui_cmd(
                "table.setXCells",
                serde_json::json!({ "sheet_id": ds_id.as_str(), "row": xr, "subcol": xs, "value": serde_json::Value::Null }),
            )?;
            return Ok(UiIntentOutcome::Engine { command_id: String::from("table.setXCells"), outcome });
        }
        return Ok(UiIntentOutcome::ShellUpdated);
    }

    let (plan, clear_reqs, frozen) = {
        let doc = app.session.document();
        let Some(ds_id) = doc.active_sheet_id.as_ref().filter(|id| doc.data_sheet(id).is_some()) else {
            return Ok(UiIntentOutcome::ShellUpdated);
        };
        let Some(ds) = doc.data_sheet(ds_id) else {
            return Ok(UiIntentOutcome::ShellUpdated);
        };
        let plan = app
            .grid
            .prepare_clipboard_selection(ds, app.locale_preset.decimal_separator)
            .map_err(|msg| EngineError::with_code(ErrorCode::Conflict, msg))?;
        let clear_reqs = if cut && !ds.frozen { plan.clear_cells_requests(ds) } else { Vec::new() };
        (plan, clear_reqs, ds.frozen)
    };
    app.interaction.last_clipboard_text = Some(plan.tsv.clone());
    if let Err(err) = app.write_clipboard_text(&plan.tsv) {
        let detail =
            if cut { format!("OS clipboard cut failed ({err}); cells were not cleared.") } else { format!("OS clipboard copy failed ({err}).") };
        return Err(
            EngineError::with_code(ErrorCode::IoError, detail).with_remediation("Retry the clipboard operation or check OS clipboard permissions.")
        );
    }
    if cut && !frozen && !clear_reqs.is_empty() {
        let last_outcome = app.execute_atomic_group(|a| {
            let mut out = None;
            for params in clear_reqs {
                out = Some(a.execute_session_ui_cmd("table.clearCells", params)?);
            }
            Ok::<_, EngineError>(out)
        })?;
        if let Some(outcome) = last_outcome {
            return Ok(UiIntentOutcome::Engine { command_id: String::from("table.clearCells"), outcome });
        }
    }
    Ok(UiIntentOutcome::ShellUpdated)
}

pub(super) fn execute_grid_clipboard_paste_with_transpose(
    app: &mut UiApp,
    start_coord: Option<curvebook_tools::GridCellCoord>,
    transpose: bool,
) -> Result<UiIntentOutcome, EngineError> {
    let Some(ds_id) = app.session.document().active_sheet_id.as_ref().filter(|id| app.session.document().data_sheet(id).is_some()).cloned() else {
        return Ok(UiIntentOutcome::ShellUpdated);
    };
    let clip = app
        .read_clipboard_text()
        .ok()
        .filter(|s| s.available)
        .and_then(|s| s.text)
        .filter(|t| !t.is_empty())
        .or_else(|| app.interaction.last_clipboard_text.clone())
        .unwrap_or_default();
    if clip.is_empty() {
        return Ok(UiIntentOutcome::ShellUpdated);
    }
    if start_coord.is_none()
        && app.grid.active_cell_for_sheet(&ds_id).is_none()
        && let Some((xr, xs)) = app.grid.active_x_cell_for_sheet(&ds_id)
    {
        if transpose {
            return Err(EngineError::with_code(ErrorCode::Conflict, "Paste Transpose is not supported on X/Time columns."));
        }
        let res = crate::grid_view::paste_text_into_active_x_cell(app, &ds_id, xr, xs, &clip)?;
        return Ok(UiIntentOutcome::Ui { command_id: String::from("table.setXCells"), result: Some(res) });
    }
    let anchor = start_coord.or_else(|| app.grid.active_cell_for_sheet(&ds_id)).unwrap_or(curvebook_tools::GridCellCoord::new(0, 0, 0));
    let paste_params = crate::grid_view::build_grid_paste_params(&ds_id, &clip, anchor, &app.locale_preset);
    let cmd_id = if transpose { "table.pasteTranspose" } else { "table.paste" };
    let outcome = app.execute_session_ui_cmd(cmd_id, paste_params)?;
    Ok(UiIntentOutcome::Engine { command_id: String::from(cmd_id), outcome })
}
