//! Five-stage human-path workflow tests for cross-file pipeline & style donors
//! and Clone Options completeness (`R34.3`).

use std::path::PathBuf;

use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, FramePreset, SheetId, SubcolumnMode, TableArchetype, XyTable};
use curvebook_engine::Session;
use curvebook_palette::PaletteId;
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::interaction::ViewportMetrics;
use serde_json::json;

use crate::human_wf_common::ensure;
use crate::human_wf_common::workflow_run::{LiveEditExpectation, LiveEditTarget, ReferenceSpec, WorkflowRun};

type TestRes = Result<(), Box<dyn std::error::Error>>;

/// Build and write a standalone external `.curvebook` donor file containing:
/// - a populated Column table (`col-donor`) with Descriptive Statistics + styled `PlainBoxed`/`Viridis` graph
/// - a populated XY table (`xy-donor`) with custom column/row titles, Descriptive Statistics, and styled `PlainBoxed`/`Viridis` graph
fn write_external_donor_archive(dir: &std::path::Path, file_name: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let mut sess = Session::new();
    sess.execute(
        "sheet.createData",
        json!({ "sheet_id": "col-donor", "title": "Donor Cohort", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false }),
    )?;
    sess.execute("table.setTitles", json!({ "sheet_id": "col-donor", "titles": ["Control", "Treated"] }))?;
    sess.execute(
        "table.setCells",
        json!({
            "sheet_id": "col-donor",
            "edits": [
                { "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 12.0 }, { "row": 2, "col": 0, "value": 14.0 },
                { "row": 0, "col": 1, "value": 20.0 }, { "row": 1, "col": 1, "value": 24.0 }, { "row": 2, "col": 1, "value": 28.0 }
            ]
        }),
    )?;
    sess.execute("stats.run", json!({ "sheet_id": "res-col-donor", "source_sheet_id": "col-donor", "kind": "descriptive" }))?;
    sess.execute("graph.create", json!({ "sheet_id": "g-col-donor", "data_sheet_id": "col-donor", "title": "Donor Column Style" }))?;
    sess.execute("graph.setSpec", json!({ "sheet_id": "g-col-donor", "palette": "PaulTolVibrant", "frame_preset": "PlainBoxed" }))?;

    sess.execute(
        "sheet.createData",
        json!({ "sheet_id": "xy-donor", "title": "Donor Dose Curve", "kind": "xy", "cols": 2, "rows": 3, "replicates": 2, "auto_graph": false }),
    )?;
    sess.execute("table.setTitles", json!({ "sheet_id": "xy-donor", "titles": ["Vehicle", "Drug"] }))?;
    sess.execute("table.setRowTitles", json!({ "sheet_id": "xy-donor", "titles": ["Low", "Mid", "High"] }))?;
    sess.execute("table.setXCells", json!({ "sheet_id": "xy-donor", "start_row": 0, "values": [1.0, 2.0, 3.0] }))?;
    sess.execute(
        "table.setCells",
        json!({
            "sheet_id": "xy-donor",
            "edits": [
                { "row": 0, "col": 0, "subcol": 0, "value": 5.0 },
                { "row": 1, "col": 0, "subcol": 0, "value": 10.0 },
                { "row": 2, "col": 0, "subcol": 0, "value": 15.0 },
                { "row": 0, "col": 1, "subcol": 0, "value": 25.0 },
                { "row": 1, "col": 1, "subcol": 0, "value": 30.0 },
                { "row": 2, "col": 1, "subcol": 0, "value": 35.0 }
            ]
        }),
    )?;
    sess.execute("stats.run", json!({ "sheet_id": "res-xy-donor", "source_sheet_id": "xy-donor", "kind": "descriptive" }))?;
    sess.execute("graph.create", json!({ "sheet_id": "g-xy-donor", "data_sheet_id": "xy-donor", "title": "Donor XY Style" }))?;
    sess.execute("graph.setSpec", json!({ "sheet_id": "g-xy-donor", "palette": "PaulTolVibrant", "frame_preset": "PlainBoxed" }))?;

    std::fs::create_dir_all(dir)?;
    let path = dir.join(file_name);
    let bytes = curvebook_format::save_project_bytes(sess.document())?;
    std::fs::write(&path, bytes)?;
    Ok(path)
}

/// Five-stage human-path test for cross-file `Apply Pipeline From` and `Apply Style From` (`R34.3`):
/// creates a single populated Column table, applies an external `.curvebook` donor pipeline onto it
/// without overwriting cells, alters the graph frame, reapplies style from the external `.curvebook`
/// donor via `Apply Style From`, verifies scalars against a fresh headless `Session` oracle, and
/// verifies live-edit recomputation.
#[test]
fn human_cross_file_apply_pipeline_and_apply_style_round_trip() -> TestRes {
    let dir = std::env::temp_dir().join(format!("cb-wf-cross-apply-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let donor_path = write_external_donor_archive(&dir, "study_donor.curvebook")?;
    let donor_path_str = donor_path.to_string_lossy().into_owned();

    let mut run = WorkflowRun::start("WF-CROSS-APPLY");
    run.set_viewport(ViewportMetrics::new(1440.0, 900.0, 1.0));

    // Stage 1 & 2: create and populate one Column table in the current project.
    let target_id = run.create_table_via_welcome("welcome.arch.column", "Cohort Target", &[])?;
    for (c, title) in ["Control", "Treated"].iter().enumerate() {
        run.enter_column_title(c, title)?;
    }
    let target_rows = [[100.0, 200.0], [110.0, 220.0], [120.0, 240.0]];
    for (r, row) in target_rows.iter().enumerate() {
        for (c, &val) in row.iter().enumerate() {
            run.enter_grid_cell(r, c, 0, &format!("{val}"))?;
        }
    }

    // Stage 3a: open Apply Pipeline From, switch to Another File…, load external donor, and commit.
    run.select_sheet(&target_id)?;
    run.click("toolbar.apply_pipeline")?;
    ensure(matches!(run.active_dialog(), ActiveDialog::ApplyPipeline { .. }), "ApplyPipeline modal must open")?;
    run.click("apply_pipeline.source.external")?;
    run.replace_textbox("apply_pipeline.donor_path", &donor_path_str)?;
    run.click("apply_pipeline.donor_load")?;
    run.click("apply_pipeline.donor.0")?;
    run.replace_textbox("apply_pipeline.prefix", "Ext ")?;
    run.commit_modal_ok()?;

    let target_desc_id = run
        .document()
        .result_sheets
        .iter()
        .find(|r| r.analysis.source_sheet_id.as_ref() == Some(&target_id))
        .ok_or("missing cross-file applied descriptive result sheet")?
        .id
        .clone();
    let target_graph_id = run
        .document()
        .graph_sheets
        .iter()
        .find(|g| g.spec.primary_source_sheet_id == target_id)
        .ok_or("missing cross-file applied graph sheet")?
        .id
        .clone();
    let gs = run.document().graph_sheet(&target_graph_id).ok_or("missing target graph")?;
    ensure(gs.spec.frame_preset == FramePreset::PlainBoxed, "cross-file applied graph must inherit PlainBoxed")?;
    ensure(gs.spec.palette == PaletteId::PaulTolVibrant, "cross-file applied graph must inherit PaulTolVibrant palette")?;

    // Stage 3b: switch frame away from PlainBoxed, then restore style from external donor via Apply Style From.
    run.select_sheet(&target_graph_id)?;
    run.click("inspector.graph.tab.axes")?;
    run.click("inspector.graph.frame.OpenL")?;
    ensure(
        run.document().graph_sheet(&target_graph_id).ok_or("graph")?.spec.frame_preset == FramePreset::OpenL,
        "frame must switch to OpenL before cross-file style apply",
    )?;
    run.open_menu_and_click("menu.change", &[], "menu.ui.applyStyleFrom.open")?;
    ensure(matches!(run.active_dialog(), ActiveDialog::ApplyStyleFrom { .. }), "ApplyStyleFrom modal must open")?;
    run.click("apply_style.source.external")?;
    run.replace_textbox("apply_style.donor_path", &donor_path_str)?;
    run.click("apply_style.donor_load")?;
    run.click("apply_style.donor.0")?;
    run.commit_modal_ok()?;
    let gs_after = run.document().graph_sheet(&target_graph_id).ok_or("missing target graph after style apply")?;
    ensure(gs_after.spec.frame_preset == FramePreset::PlainBoxed, "cross-file Apply Style From must restore PlainBoxed")?;
    ensure(gs_after.spec.palette == PaletteId::PaulTolVibrant, "cross-file Apply Style From must restore PaulTolVibrant")?;

    // Stage 4: verify Target's applied Descriptive Statistics scalars against an independent headless Session oracle.
    let mut ref_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, target_rows.len()).map_err(|e| e.to_string())?;
    ref_col.data_sets[0].title = String::from("Control");
    ref_col.data_sets[1].title = String::from("Treated");
    for (r, row) in target_rows.iter().enumerate() {
        for (c, &val) in row.iter().enumerate() {
            ref_col.data_sets[c].cells[r][0] = Cell::number(val);
        }
    }
    let ref_sheet = DataSheet::new("ref-col-cross", "Cohort Target", TableArchetype::Column(ref_col)).map_err(|e| e.to_string())?;
    run.verify_reference(
        ReferenceSpec::for_result(target_desc_id.clone(), |sess| {
            sess.execute("analysis.run", json!({ "sheet_id": "ref-desc-cross", "source_sheet_id": "ref-col-cross", "kind": "descriptive" }))
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
        .with_reference_sheet(ref_sheet)?
        .ref_result_id(SheetId::new("ref-desc-cross"))
        .scalar("Mean", Some(0), 1e-9, 1e-9)
        .scalar("SD", Some(0), 1e-9, 1e-9)
        .scalar("Mean", Some(1), 1e-9, 1e-9)
        .scalar("SD", Some(1), 1e-9, 1e-9),
    )?;

    // Stage 5: live edit updates the cross-file applied result sheet reactively.
    let target_edit_id = target_id.clone();
    run.live_edit_all(
        LiveEditTarget::gui(move |r| {
            r.select_sheet(&target_edit_id)?;
            r.enter_grid_cell(0, 0, 0, "160")
        }),
        vec![LiveEditExpectation::scalar_changed(target_desc_id, "Mean", Some(0), 1e-3)],
    )?;

    let _ = std::fs::remove_dir_all(&dir);
    run.finish()?;
    Ok(())
}

/// Five-stage human-path test for cross-file `Clone Pipeline` + Clone Options completeness (`R34.3`):
/// clones an XY pipeline from an external `.curvebook` file into a fresh project with
/// `clear_column_titles`, `clear_row_titles`, and `override_replicates` enabled, enters fresh data,
/// verifies descriptive statistics against a fresh headless `Session` oracle, and verifies live-edit recomputation.
#[test]
fn human_cross_file_clone_pipeline_and_clone_options_completeness() -> TestRes {
    let dir = std::env::temp_dir().join(format!("cb-wf-cross-clone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let donor_path = write_external_donor_archive(&dir, "xy_donor.curvebook")?;
    let donor_path_str = donor_path.to_string_lossy().into_owned();

    let mut run = WorkflowRun::start("WF-CROSS-CLONE");
    run.set_viewport(ViewportMetrics::new(1440.0, 900.0, 1.0));

    // Stage 1 & 3a: open Reuse an Analysis -> Clone Pipeline on an empty project, load external donor, configure Clone Options.
    run.click("welcome.mode.reuse")?;
    run.click("welcome.mode.clone")?;
    run.replace_textbox("welcome.clone.donor_path", &donor_path_str)?;
    run.click("welcome.clone.donor_load")?;
    run.click("welcome.clone.source.xy-donor")?;

    run.click("welcome.btn.clone_options")?;
    run.click("welcome.clone.clear_data")?;
    run.click("welcome.clone.clear_column_titles")?;
    run.click("welcome.clone.clear_row_titles")?;
    run.click("welcome.clone.override_replicates")?;
    run.click("welcome.clone.override_replicates_count.inc")?;
    run.click("welcome.clone_modal.apply")?;
    run.click("welcome.btn.create")?;

    let cloned_id = run.document().data_sheets.first().ok_or("missing cloned XY table")?.id.clone();
    {
        let ds = run.document().data_sheet(&cloned_id).ok_or("cloned ds")?;
        let TableArchetype::Xy(xy) = &ds.archetype else {
            return Err("expected cloned XY table".into());
        };
        ensure(xy.y_subcolumn_mode == SubcolumnMode::RawReplicates(3), format!("expected RawReplicates(3), got {:?}", xy.y_subcolumn_mode))?;
        ensure(xy.data_sets[0].title == "A" && xy.data_sets[1].title == "B", "column titles must be cleared to A, B")?;
        ensure(xy.row_titles.iter().all(String::is_empty), "row titles must be cleared")?;
    }
    let cloned_res_id = run
        .document()
        .result_sheets
        .iter()
        .find(|r| r.analysis.source_sheet_id.as_ref() == Some(&cloned_id))
        .ok_or("missing cloned descriptive result sheet")?
        .id
        .clone();

    // Stage 2: enter fresh Y measurements into the cloned table.
    run.select_sheet(&cloned_id)?;
    let fresh_rows = [[10.0, 40.0], [20.0, 50.0], [30.0, 60.0]];
    for (r, row) in fresh_rows.iter().enumerate() {
        for (c, &val) in row.iter().enumerate() {
            run.enter_grid_cell(r, c, 0, &format!("{val}"))?;
        }
    }

    // Stage 3: configure the cloned graph by applying a donor graph style from the external file.
    let cloned_graph_id = run.document().graph_sheets.first().ok_or("missing cloned graph sheet")?.id.clone();
    run.select_sheet(&cloned_graph_id)?;
    run.open_menu_and_click("menu.change", &[], "menu.ui.applyStyleFrom.open")?;
    run.click("apply_style.source.external")?;
    run.replace_textbox("apply_style.donor_path", &donor_path_str)?;
    run.click("apply_style.donor_load")?;
    run.commit_modal_ok()?;
    let styled_cloned = run.document().graph_sheet(&cloned_graph_id).ok_or("cloned graph after applyStyleFrom")?;
    ensure(styled_cloned.spec.palette == PaletteId::PaulTolVibrant, "cloned graph must receive external donor palette")?;
    ensure(styled_cloned.spec.frame_preset == FramePreset::PlainBoxed, "cloned graph must receive external donor frame preset")?;

    // Stage 4: verify cloned Descriptive Statistics against a fresh headless Session oracle.
    let mut ref_xy = XyTable::new(SubcolumnMode::RawReplicates(3), 2, 3).map_err(|e| e.to_string())?;
    for (r, x) in [1.0, 2.0, 3.0].iter().enumerate() {
        ref_xy.x_cells[r][0] = Cell::number(*x);
    }
    for (r, row) in fresh_rows.iter().enumerate() {
        for (c, &val) in row.iter().enumerate() {
            ref_xy.data_sets[c].cells[r][0] = Cell::number(val);
        }
    }
    let ref_sheet = DataSheet::new("ref-xy-clone", "Cloned XY", TableArchetype::Xy(ref_xy)).map_err(|e| e.to_string())?;
    run.verify_reference(
        ReferenceSpec::for_result(cloned_res_id.clone(), |sess| {
            sess.execute("analysis.run", json!({ "sheet_id": "ref-desc-clone", "source_sheet_id": "ref-xy-clone", "kind": "descriptive" }))
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
        .with_reference_sheet(ref_sheet)?
        .ref_result_id(SheetId::new("ref-desc-clone"))
        .scalar("Mean", Some(0), 1e-9, 1e-9)
        .scalar("SD", Some(0), 1e-9, 1e-9)
        .scalar("Mean", Some(1), 1e-9, 1e-9)
        .scalar("SD", Some(1), 1e-9, 1e-9),
    )?;

    // Stage 5: live edit recomputes cloned result reactively.
    let edit_id = cloned_id.clone();
    run.live_edit_all(
        LiveEditTarget::gui(move |r| {
            r.select_sheet(&edit_id)?;
            r.enter_grid_cell(0, 0, 0, "70")
        }),
        vec![LiveEditExpectation::scalar_changed(cloned_res_id, "Mean", Some(0), 1e-3)],
    )?;

    let _ = std::fs::remove_dir_all(&dir);
    run.finish()?;
    Ok(())
}
