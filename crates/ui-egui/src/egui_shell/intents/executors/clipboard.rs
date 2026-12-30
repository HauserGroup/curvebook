//! Grid, workspace, and canvas clipboard copy/cut/paste intent executors.

use curvebook_doc::{ErrorCode, SheetId};
use curvebook_engine::EngineError;

use crate::UiApp;
use crate::egui_shell::intents::UiIntentOutcome;

fn build_canvas_paste_bounds(anchor_pt: Option<[f64; 2]>, w: f64, h: f64) -> Option<Vec<f64>> {
    anchor_pt.map(|[x, y]| vec![x.max(4.0), y.max(4.0), w, h])
}

/// Error for a clipboard that exists but could not be read, reported instead of pasting an older copy.
pub(super) fn clipboard_read_error(err: &crate::UiError) -> EngineError {
    EngineError::with_code(ErrorCode::IoError, format!("OS clipboard paste failed ({err}); nothing was pasted."))
        .with_remediation("Copy the content again, then retry the paste.")
}

/// Compare clipboard text with the text the app wrote, ignoring the line endings and the trailing
/// newline that an operating system may change.
fn is_same_clipboard_text(a: &str, b: &str) -> bool {
    a.trim_end_matches(['\r', '\n']).lines().eq(b.trim_end_matches(['\r', '\n']).lines())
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
    let has_internal_copy = app.interaction.last_copied_result_table.is_some() || app.interaction.last_clipboard_image_png.is_some();
    let current_os_text = match app.read_clipboard_text() {
        Ok(status) => status.text.filter(|_| status.available),
        // Without the clipboard's content, an internal copy cannot be shown to be current.
        Err(err) if has_internal_copy => return Err(clipboard_read_error(&err)),
        Err(_) => None,
    };
    if let Some(copied) = app.interaction.last_copied_result_table.clone() {
        let clipboard_changed =
            current_os_text.as_deref().is_some_and(|os_text| !copied.copied_tsv.is_empty() && !is_same_clipboard_text(os_text, &copied.copied_tsv));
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

fn stage_hidden_or_modal_open(app: &UiApp) -> bool {
    app.egui_views.launcher_open || app.nav.welcome.open || app.nav.gallery.open || app.has_open_modal()
}

pub(super) fn execute_workspace_copy(app: &mut UiApp, dpi: u16) -> Result<UiIntentOutcome, EngineError> {
    if stage_hidden_or_modal_open(app) {
        return Ok(UiIntentOutcome::ShellUpdated);
    }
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
    if stage_hidden_or_modal_open(app) {
        return Ok(UiIntentOutcome::ShellUpdated);
    }
    let (plan, clear_reqs, clear_x_req) = {
        let doc = app.session.document();
        let Some(ds_id) = doc.active_sheet_id.as_ref().filter(|id| doc.data_sheet(id).is_some()) else {
            return Ok(UiIntentOutcome::ShellUpdated);
        };
        let Some(ds) = doc.data_sheet(ds_id) else {
            return Ok(UiIntentOutcome::ShellUpdated);
        };
        if cut && ds.frozen {
            return Ok(UiIntentOutcome::ShellUpdated);
        }
        let plan = app
            .grid
            .prepare_clipboard_selection(ds, app.locale_preset.decimal_separator)
            .map_err(|msg| EngineError::with_code(ErrorCode::Conflict, msg))?;
        if cut && matches!(plan.target, crate::grid_view::GridClipboardTarget::WholeSheetFallback) {
            return Ok(UiIntentOutcome::ShellUpdated);
        }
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
    if stage_hidden_or_modal_open(app) {
        return Ok(UiIntentOutcome::ShellUpdated);
    }
    let Some(ds_id) = app.session.document().active_sheet_id.as_ref().filter(|id| app.session.document().data_sheet(id).is_some()).cloned() else {
        return Ok(UiIntentOutcome::ShellUpdated);
    };
    if start_coord.is_none() && app.grid.has_discontiguous_selection_for_sheet(&ds_id) {
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            "Cannot paste into a non-contiguous selection. Select a single cell or contiguous range first.",
        ));
    }
    let Some(clip) = app.read_paste_text().map_err(|err| clipboard_read_error(&err))? else {
        return Ok(UiIntentOutcome::ShellUpdated);
    };
    if start_coord.is_none() && app.grid.active_cell_for_sheet(&ds_id).is_none() {
        let x_anchor = app
            .grid
            .active_x_range_for_sheet(&ds_id)
            .map(|((ar, asub), (xr, xs))| (ar.min(xr), asub.min(xs)))
            .or_else(|| app.grid.active_x_cell_for_sheet(&ds_id));
        if let Some((xr, xs)) = x_anchor {
            if transpose {
                return Err(EngineError::with_code(ErrorCode::Conflict, "Paste Transpose is not supported on X/Time columns."));
            }
            let res = crate::grid_view::paste_text_into_active_x_cell(app, &ds_id, xr, xs, &clip)?;
            return Ok(UiIntentOutcome::Ui { command_id: String::from("table.setXCells"), result: Some(res) });
        }
    }
    let Some(anchor) = start_coord.or_else(|| app.grid.paste_anchor_for_sheet(&ds_id)) else {
        return Err(EngineError::with_code(ErrorCode::Conflict, "Select a cell before pasting."));
    };
    let paste_params = crate::grid_view::build_grid_paste_params_with_transpose(&ds_id, &clip, anchor, &app.locale_preset, transpose);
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

    fn app_with_result_table_and_graph() -> UiApp {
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
        app
    }

    #[test]
    fn canvas_paste_ignores_stale_result_table_after_external_clipboard_change_cb1884() {
        let mut app = app_with_result_table_and_graph();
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

    #[test]
    fn canvas_paste_accepts_a_result_table_whose_line_endings_the_os_changed() {
        let mut app = app_with_result_table_and_graph();
        let _ = crate::dialogs_canvas::copy_result_table_to_clipboard(&mut app, "r1", true);
        let copied = app.read_clipboard_text().ok().and_then(|s| s.text).expect("copied table text");
        app.write_clipboard_text(&format!("{}\r\n", copied.trim_end().replace('\n', "\r\n"))).expect("Windows-style clipboard text");
        execute_canvas_paste(&mut app, &SheetId::new("g1"), None).expect("canvas paste");
        let gs = app.document().graph_sheet(&SheetId::new("g1")).expect("g1");
        assert_eq!(gs.spec.annotations.len(), 1);
    }

    #[derive(Debug)]
    struct UnreadableClipboard;

    impl crate::PlatformClipboardAdapter for UnreadableClipboard {
        fn write_text(&self, _text: &str) -> Result<crate::OsAdapterStatus, crate::UiOsError> {
            Ok(crate::OsAdapterStatus::unavailable("test", "unused"))
        }

        fn write_bundle(&self, _bundle: &crate::ClipboardBundle) -> Result<crate::OsAdapterStatus, crate::UiOsError> {
            Ok(crate::OsAdapterStatus::unavailable("test", "unused"))
        }

        fn read_text(&self) -> Result<crate::OsAdapterStatus, crate::UiOsError> {
            Err(crate::UiOsError::Clipboard(String::from("timed out")))
        }
    }

    #[test]
    fn paste_reports_an_unreadable_clipboard_instead_of_pasting_an_older_copy() {
        let mut app = app_with_result_table_and_graph();
        let _ = crate::dialogs_canvas::copy_result_table_to_clipboard(&mut app, "r1", true);
        app.interaction.last_clipboard_text = Some(String::from("77"));
        app.set_clipboard_adapter(std::sync::Arc::new(UnreadableClipboard));

        let canvas_err = execute_canvas_paste(&mut app, &SheetId::new("g1"), None).expect_err("canvas paste must report the failure");
        assert!(canvas_err.to_string().contains("timed out"), "{canvas_err}");
        assert!(app.document().graph_sheet(&SheetId::new("g1")).expect("g1").spec.annotations.is_empty());

        app.execute_command("sheet.select", serde_json::json!({ "sheet_id": "d1" })).expect("select data");
        let grid_err = super::execute_grid_clipboard_paste_with_transpose(&mut app, None, false).expect_err("grid paste must report the failure");
        assert!(grid_err.to_string().contains("timed out"), "{grid_err}");
        let cell = app.document().data_sheet(&SheetId::new("d1")).and_then(|ds| ds.cell(curvebook_doc::CellCoord::new(0, 0, 0)));
        assert!(cell.is_none_or(curvebook_doc::Cell::is_empty), "stale text must not be pasted");
    }

    #[test]
    fn x_range_paste_anchors_top_left_and_x_range_cut_clears_entire_range() {
        let mut app = UiApp::new();
        let clip = std::sync::Arc::new(crate::StubPlatformClipboardAdapter::new());
        app.set_clipboard_adapter(clip.clone());
        app.execute_command("sheet.createData", serde_json::json!({ "sheet_id": "xy1", "kind": "xy", "cols": 1, "rows": 4 })).expect("create xy");
        for (r, v) in [10.0, 20.0, 30.0, 40.0].into_iter().enumerate() {
            app.execute_command("table.setXCells", serde_json::json!({ "sheet_id": "xy1", "row": r, "subcol": 0, "value": v })).expect("set x");
        }
        let sid = SheetId::new("xy1");
        // Forward X selection anchor=(0,0) -> active=(2,0): paste must anchor at top row 0, not trailing row 2.
        app.grid.select_x_range_for_sheet(&sid, (0, 0), (2, 0), vec![0, 1, 2]);
        clip.seed_text("77\n88");
        super::execute_grid_clipboard_paste_with_transpose(&mut app, None, false).expect("paste x range");
        let ds = app.document().data_sheet(&sid).expect("xy1");
        assert_eq!(ds.x_or_time_cell(0, 0).and_then(curvebook_doc::Cell::active_number), Some(77.0));
        assert_eq!(ds.x_or_time_cell(1, 0).and_then(curvebook_doc::Cell::active_number), Some(88.0));
        assert_eq!(ds.x_or_time_cell(2, 0).and_then(curvebook_doc::Cell::active_number), Some(30.0));
        assert_eq!(ds.x_or_time_cell(3, 0).and_then(curvebook_doc::Cell::active_number), Some(40.0));

        // Reverse X selection anchor=(2,0) -> active=(1,0): cut must copy & clear BOTH rows 1 and 2, leaving 0 and 3 intact.
        app.grid.select_x_range_for_sheet(&sid, (2, 0), (1, 0), vec![1, 2]);
        super::execute_grid_clipboard_copy(&mut app, true).expect("cut x range");
        let ds_after = app.document().data_sheet(&sid).expect("xy1");
        assert_eq!(ds_after.x_or_time_cell(0, 0).and_then(curvebook_doc::Cell::active_number), Some(77.0));
        assert!(ds_after.x_or_time_cell(1, 0).is_none_or(curvebook_doc::Cell::is_empty));
        assert!(ds_after.x_or_time_cell(2, 0).is_none_or(curvebook_doc::Cell::is_empty));
        assert_eq!(ds_after.x_or_time_cell(3, 0).and_then(curvebook_doc::Cell::active_number), Some(40.0));
        let cut_txt = clip.last_text().unwrap_or_default();
        assert!(cut_txt.contains("88") && cut_txt.contains("30"), "unexpected cut X TSV: {cut_txt:?}");
    }

    #[test]
    fn discontiguous_paste_refused_and_unselected_cut_is_noop() {
        let mut app = UiApp::new();
        let clip = std::sync::Arc::new(crate::StubPlatformClipboardAdapter::new());
        app.set_clipboard_adapter(clip.clone());
        app.execute_command("sheet.createData", serde_json::json!({ "sheet_id": "d1", "kind": "column", "cols": 2, "rows": 4 })).expect("create d1");
        app.execute_command("table.setCells", serde_json::json!({ "sheet_id": "d1", "rows": [[10.0, 11.0], [20.0, 21.0], [30.0, 31.0]] }))
            .expect("seed d1");
        let sid = SheetId::new("d1");

        // Unselected Cut (F14b): must not clobber clipboard or mutate cells.
        app.grid.clear_selection();
        clip.seed_text("KEEP_ME");
        super::execute_grid_clipboard_copy(&mut app, true).expect("cut unselected noop");
        assert_eq!(clip.last_text().as_deref(), Some("KEEP_ME"));
        assert_eq!(
            app.document().data_sheet(&sid).and_then(|d| d.cell(curvebook_doc::CellCoord::new(0, 0, 0))).and_then(curvebook_doc::Cell::active_number),
            Some(10.0)
        );

        // Discontiguous paste (F12): must return Conflict and leave unselected gap cell (1,0) untouched.
        app.grid
            .set_selected_coords_for_sheet(&sid, vec![curvebook_tools::GridCellCoord::new(0, 0, 0), curvebook_tools::GridCellCoord::new(2, 0, 0)]);
        clip.seed_text("888\n999");
        let err = super::execute_grid_clipboard_paste_with_transpose(&mut app, None, false).expect_err("discontiguous paste must conflict");
        assert_eq!(err.code, curvebook_doc::ErrorCode::Conflict);
        assert_eq!(
            app.document().data_sheet(&sid).and_then(|d| d.cell(curvebook_doc::CellCoord::new(1, 0, 0))).and_then(curvebook_doc::Cell::active_number),
            Some(20.0)
        );
    }

    #[test]
    fn large_table_multi_range_hole_refuses_paste_f18() {
        let mut doc = ProjectDocument::default();
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2_500).expect("col");
        col.data_sets[0].cells[1][0] = curvebook_doc::Cell::number(42.0);
        doc.add_data_sheet(DataSheet::new("big", "Big", TableArchetype::Column(col)).expect("ds")).expect("add");
        doc.select_in_navigator(&SheetId::new("big")).expect("select");
        let mut app = UiApp::from_session(Session::from_document(doc));
        let clip = std::sync::Arc::new(crate::StubPlatformClipboardAdapter::new());
        app.set_clipboard_adapter(clip.clone());
        let sid = SheetId::new("big");
        let ds = app.document().data_sheet(&sid).expect("big").clone();

        // Select all 5,000 cells (> 4,096) then Cmd+Click (1, 0) to carve a deselected hole via selected_ranges.
        app.grid.select_single_for_sheet(&sid, curvebook_tools::GridCellCoord::new(0, 0, 0));
        app.grid.extend_shift_range(&ds, curvebook_tools::GridCellCoord::new(2_499, 1, 0));
        app.grid.toggle_cmd_selection(&ds, curvebook_tools::GridCellCoord::new(1, 0, 0));
        assert!(app.grid.selected_ranges_for_sheet(&sid).len() > 1, "expected multi-range hole representation");
        assert!(app.grid.has_discontiguous_selection_for_sheet(&sid), "F18: multi-range hole must be treated as discontiguous");

        clip.seed_text("901\n902\n903");
        let err = super::execute_grid_clipboard_paste_with_transpose(&mut app, None, false).expect_err("F18: paste into multi-range hole must fail");
        assert_eq!(err.code, curvebook_doc::ErrorCode::Conflict);
        assert_eq!(
            app.document().data_sheet(&sid).and_then(|d| d.cell(curvebook_doc::CellCoord::new(1, 0, 0))).and_then(curvebook_doc::Cell::active_number),
            Some(42.0),
            "F18: deselected hole cell (1,0) must remain untouched"
        );
    }
}
