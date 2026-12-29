//! Five-stage human-path workflow test for retroactive Table Structure Inspector controls (`R34.8` Slice 3).

use curvebook_doc::{ColumnDesignHint, SequenceProgression, SheetId, TableArchetype, XColumnMode};
use curvebook_ui_egui::interaction::ViewportMetrics;
use serde_json::json;

use crate::human_wf_common::{
    TestRes, ensure,
    workflow_run::{LiveEditExpectation, LiveEditTarget, ReferenceSpec, WorkflowRun},
};

/// Five-stage human-path workflow verifying retroactive Table Structure Inspector controls:
/// 1. Create an XY kinetics table via Welcome Hub.
/// 2. Enter manual (X, Y) observations in the grid.
/// 3. Configure X Column mode retroactively to Generated Sequence (confirming the overwrite card),
///    switch to Geometric progression, edit Start=2 / Ratio=2 via Table Inspector, and run Linear Regression.
/// 4. Verify GUI regression scalars (`slope`, `intercept`) against a fresh headless `Session` oracle.
/// 5. Live-edit a Y cell and verify the linked result sheet stays `UpToDate` and updates, then verify
///    Column Design `Paired / RM` toggle on a second created Column sheet.
#[test]
fn human_table_structure_retroactive_xy_mode_and_column_design_workflow() -> TestRes {
    let mut run = WorkflowRun::start("WF-TABLE-STRUCTURE");
    run.set_viewport(ViewportMetrics::new(1440.0, 900.0, 1.0));

    // Stage 1 (Create): Create an XY table from Welcome Hub.
    let xy_id = run.create_table_via_welcome("welcome.arch.xy", "Kinetics Retroactive", &["welcome.stepper.cols.dec"])?;

    // Stage 2 (Enter): Populate 4 manual (X, Y) rows.
    let init_x = [10.0, 20.0, 30.0, 40.0];
    let init_y = [5.0, 9.0, 17.0, 33.0];
    for r in 0..4 {
        run.enter_x_cell(r, 0, &format!("{}", init_x[r]))?;
        run.enter_grid_cell(r, 0, 0, &format!("{}", init_y[r]))?;
    }

    // Stage 3 (Configure): Switch X Column -> Generated Sequence (confirming manual X overwrite),
    // switch progression to Geometric, set Start=2, Ratio=2 (X = 2, 4, 8, 16; Y = 5, 9, 17, 33 => slope = 2.0, intercept = 1.0),
    // then run Linear Regression via Analyze.
    run.inspector_click("inspector.table.x_mode.dropdown")?;
    run.click("inspector.table.x_mode.opt.generated_sequence")?;
    run.inspector_click("inspector.table.x_mode.confirm_apply")?;
    run.inspector_click("inspector.table.x_mode.seq.geometric")?;
    run.inspector_replace_textbox("inspector.table.x_mode.seq.start", "2")?;
    run.inspector_replace_textbox("inspector.table.x_mode.seq.step", "2")?;
    run.inspector_click("inspector.table.x_mode.seq.apply")?;

    ensure(
        matches!(
            &run.document().data_sheet(&xy_id).ok_or("missing xy_id")?.archetype,
            TableArchetype::Xy(xy)
                if matches!(xy.x_mode, XColumnMode::GeneratedSequence { start, step, progression: SequenceProgression::Geometric }
                    if (start - 2.0).abs() < 1e-9 && (step - 2.0).abs() < 1e-9)
        ),
        "XY table must update to Geometric GeneratedSequence(2, 2) via Table Inspector",
    )?;

    let res_id = run.run_analyze_entry("Linear", "analyze.entry.fit.linear")?;

    // Stage 4 (Verify): Compare GUI regression scalars against a fresh headless `Session` oracle.
    run.verify_reference(
        ReferenceSpec::for_result(res_id.clone(), move |s| {
            s.execute("sheet.createData", json!({ "sheet_id": "xy-ref", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false }))
                .map_err(|e| e.to_string())?;
            s.execute("table.setCells", json!({ "sheet_id": "xy-ref", "rows": [[5.0], [9.0], [17.0], [33.0]] })).map_err(|e| e.to_string())?;
            s.execute(
                "table.setXyMode",
                json!({ "sheet_id": "xy-ref", "x_mode": { "GeneratedSequence": { "start": 2.0, "step": 2.0, "progression": "Geometric" } } }),
            )
            .map_err(|e| e.to_string())?;
            s.execute("fit.run", json!({ "sheet_id": "res-ref", "source_sheet_id": "xy-ref", "kind": "linear_regression" }))
                .map_err(|e| e.to_string())?;
            Ok(())
        })
        .ref_result_id(SheetId::new("res-ref"))
        .scalar("Slope", Some(0), 1e-6, 1e-6)
        .scalar("YIntercept", Some(0), 1e-6, 1e-6),
    )?;

    // Stage 5 (LiveEdit): Edit a Y cell on the active XY sheet and verify result sheet updates & stays UpToDate.
    run.select_sheet(&xy_id)?;
    run.live_edit(
        LiveEditTarget::sheet_grid_cell(xy_id.clone(), 3, 0, 0, "49"),
        LiveEditExpectation::scalar_changed(res_id, "Slope", Some(0), 1e-2),
    )?;

    // Also verify Column Design segmented control on a second created Column sheet.
    let col_id = run.create_table_via_welcome("welcome.arch.column", "Matched Design", &[])?;
    run.inspector_click("inspector.table.design.paired")?;
    ensure(
        matches!(
            &run.document().data_sheet(&col_id).ok_or("missing col_id")?.archetype,
            TableArchetype::Column(c) if c.design_hint == ColumnDesignHint::PairedRepeatedMeasures && c.row_titles_expanded
        ),
        "Column Design segmented control must switch to PairedRepeatedMeasures and expand row titles",
    )?;

    run.finish()
}
