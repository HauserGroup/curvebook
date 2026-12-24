//! Grid, workspace, and canvas clipboard copy/cut/paste intent executors.

use curvebook_doc::{ErrorCode, SheetId};
use curvebook_engine::EngineError;

use crate::UiApp;
use crate::egui_shell::intents::UiIntentOutcome;

fn build_canvas_paste_bounds(anchor_pt: Option<[f64; 2]>, w: f64, h: f64) -> Option<Vec<f64>> {
    anchor_pt.map(|[x, y]| vec![x.max(4.0), y.max(4.0), w, h])
}

fn execute_paste_image_bytes(
    app: &mut UiApp,
    target_sheet_id: &SheetId,
    anchor_pt: Option<[f64; 2]>,
    bytes: Vec<u8>,
) -> Result<UiIntentOutcome, EngineError> {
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
    execute_paste_image_bytes(app, target_sheet_id, anchor_pt, bytes)
}

pub(super) fn execute_canvas_paste(app: &mut UiApp, target_sheet_id: &SheetId, anchor_pt: Option<[f64; 2]>) -> Result<UiIntentOutcome, EngineError> {
    if let Ok(Some(bytes)) = app.read_clipboard_image() {
        app.interaction.last_clipboard_image_png = Some(bytes.clone());
        return execute_paste_image_bytes(app, target_sheet_id, anchor_pt, bytes);
    }
    let current_os_text = app.read_clipboard_text().ok().filter(|s| s.available).and_then(|s| s.text);
    if let Some(copied) = app.interaction.last_copied_result_table.clone() {
        let clipboard_changed = current_os_text.as_deref().is_some_and(|os_text| !copied.copied_tsv.is_empty() && os_text != copied.copied_tsv);
        if clipboard_changed {
            app.interaction.last_copied_result_table = None;
        } else {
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
    let (plan, clear_reqs, clear_x_req) = {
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
        let clear_x_req =
            if cut && !crate::egui_shell::data_grid::shortcuts::is_x_column_readonly(ds) { plan.clear_x_cell_request(ds) } else { None };
        (plan, clear_reqs, clear_x_req)
    };
    app.interaction.last_clipboard_text = Some(plan.tsv.clone());
    app.interaction.last_copied_result_table = None;
    if let Err(err) = app.write_clipboard_text(&plan.tsv) {
        let detail =
            if cut { format!("OS clipboard cut failed ({err}); cells were not cleared.") } else { format!("OS clipboard copy failed ({err}).") };
        return Err(
            EngineError::with_code(ErrorCode::IoError, detail).with_remediation("Retry the clipboard operation or check OS clipboard permissions.")
        );
    }
    if let Some(params) = clear_x_req {
        let outcome = app.execute_session_ui_cmd("table.setXCells", params)?;
        return Ok(UiIntentOutcome::Engine { command_id: String::from("table.setXCells"), outcome });
    }
    if !clear_reqs.is_empty() {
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
    let anchor = start_coord.or_else(|| app.grid.paste_anchor_for_sheet(&ds_id)).unwrap_or(curvebook_tools::GridCellCoord::new(0, 0, 0));
    let paste_params = crate::grid_view::build_grid_paste_params(&ds_id, &clip, anchor, &app.locale_preset);
    let cmd_id = if transpose { "table.pasteTranspose" } else { "table.paste" };
    let outcome = app.execute_session_ui_cmd(cmd_id, paste_params)?;
    Ok(UiIntentOutcome::Engine { command_id: String::from(cmd_id), outcome })
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, GraphSheet, ProjectDocument, ResultCell, ResultSheet,
        ResultTab, ResultTabKind, SheetId, TableArchetype,
    };
    use curvebook_engine::Session;

    use super::execute_canvas_paste;
    use crate::UiApp;

    #[test]
    fn canvas_paste_ignores_stale_result_table_after_external_clipboard_change_cb1884() {
        let mut doc = ProjectDocument::default();
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("col");
        let ds = DataSheet::new("d1", "Data 1", TableArchetype::Column(col)).expect("ds");
        let gs = GraphSheet::new_uninitialized_for_data("g1", &ds).expect("gs");
        doc.add_data_sheet(ds).expect("add ds");
        let spec = AnalysisSpec::new("r1", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec");
        let mut rs = ResultSheet::new(spec).expect("rs");
        rs.tabs.push(ResultTab {
            id: String::from("summary"),
            title: String::from("Summary"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Mean")],
            row_labels: vec![String::from("Group A")],
            rows: vec![vec![ResultCell::Number { value: 42.0, prefix: None, units: None }]],
            footnotes: Vec::new(),
        });
        doc.add_result_sheet(rs).expect("add rs");
        doc.add_graph_sheet(gs).expect("add gs");
        doc.select_in_navigator(&SheetId::new("g1")).expect("select g1");

        let mut app = UiApp::from_session(Session::from_document(doc));
        app.set_clipboard_adapter(std::sync::Arc::new(crate::StubPlatformClipboardAdapter::new()));
        let _ = crate::dialogs_canvas::copy_result_table_to_clipboard(&mut app, "r1", true);
        assert!(app.interaction.last_copied_result_table.is_some());

        // Simulate copying unrelated text in another application.
        app.write_clipboard_text("copied from browser").expect("overwrite clipboard");
        execute_canvas_paste(&mut app, &SheetId::new("g1"), None).expect("canvas paste");
        let gs = app.document().graph_sheet(&SheetId::new("g1")).expect("g1");
        assert!(gs.spec.annotations.is_empty(), "stale result table must NOT be pasted after clipboard changed");
        assert!(app.interaction.last_copied_result_table.is_none(), "stale result table reference must be cleared");

        // Copying again without external overwrite must still paste the result table.
        let _ = crate::dialogs_canvas::copy_result_table_to_clipboard(&mut app, "r1", true);
        execute_canvas_paste(&mut app, &SheetId::new("g1"), None).expect("canvas paste matching clipboard");
        let gs2 = app.document().graph_sheet(&SheetId::new("g1")).expect("g1");
        assert_eq!(gs2.spec.annotations.len(), 1, "fresh result table matching clipboard must paste onto graph");
    }
}
