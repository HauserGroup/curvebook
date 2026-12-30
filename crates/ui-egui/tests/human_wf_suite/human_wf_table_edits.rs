#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::needless_pass_by_value)]

//! Five-stage human-path acceptance workflow for structural table edits & Fill Series (`R34.8`).

use curvebook_doc::CellCoord;
use serde_json::json;

use crate::human_wf_common::workflow_run::{LiveEditExpectation, LiveEditTarget, ReferenceSpec, WorkflowRun};
use crate::human_wf_common::{TestRes, ensure};

#[test]
fn human_wf_fill_series_reverse_and_delete_rows_cols_linear_regression() -> TestRes {
    let mut run = WorkflowRun::start("WF-R34.8");

    // Stage 1 (Create): create an XY data table with >= 2 Y columns via Welcome Hub.
    let ds_id = run.create_table_via_welcome("welcome.arch.xy", "Dose Series", &["welcome.stepper.cols.inc"])?;
    let initial_cols = run.document().data_sheet(&ds_id).ok_or("missing ds")?.archetype.column_count();
    let initial_rows = run.document().data_sheet(&ds_id).ok_or("missing ds")?.archetype.row_count();
    ensure(initial_cols >= 2 && initial_rows >= 6, format!("unexpected XY shape {initial_rows}x{initial_cols}"))?;

    // Stage 2 (Enter): populate X column via Insert > Fill Series…, paste Y data, delete column B,
    // reverse row order via Edit > Sort Rows > Reverse Row Order, and delete row 0 via row context menu.
    run.open_menu_and_click("menu.insert", &[], "menu.ui.table.fillSeries.open")?;
    let expected_preview = format!("1, 2, 3, 4, 5, \u{2026}, {initial_rows}");
    let preview = run.frame_meta().find_by_widget_id("dialog.table.fill_series.preview").ok_or("missing fill series preview")?;
    ensure(preview.value == Some(json!(expected_preview)), format!("unexpected preview: {:?}", preview.value))?;
    run.click("modal.ok")?;

    let tsv: String = (1..=initial_rows).map(|i| format!("{}\t{}", i * 2, i * 100)).collect::<Vec<_>>().join("\n");
    run.click("grid.cell.0.0.0")?;
    run.paste_clipboard(&tsv)?;

    // Delete column B via column-header context menu.
    run.right_click("grid.col_title.1")?;
    run.click("grid.col_hdr.delete_column")?;
    ensure(
        run.document().data_sheet(&ds_id).ok_or("missing ds")?.archetype.column_count() == initial_cols - 1,
        "expected column count to decrease by 1 after deleting column B",
    )?;

    // Reverse row order via Edit > Sort Rows > Reverse Row Order.
    run.open_menu_and_click("menu.edit", &["menu.edit.sort_rows"], "menu.ui.table.reverseRows")?;
    {
        let ds = run.document().data_sheet(&ds_id).ok_or("missing ds")?;
        #[allow(clippy::cast_precision_loss)]
        let top_x = initial_rows as f64;
        ensure(ds.archetype.x_or_time_cell(0, 0).and_then(|c| c.active_number()) == Some(top_x), "expected X[0] == initial_rows after reverse")?;
        ensure(
            ds.archetype.data_cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()) == Some(top_x * 2.0),
            "expected Y[0] == 2 * initial_rows after reverse",
        )?;
    }

    // Delete top row via cell right-click context menu.
    run.right_click("grid.cell.0.0.0")?;
    run.click("grid.ctx.delete_rows")?;
    ensure(
        run.document().data_sheet(&ds_id).ok_or("missing ds")?.archetype.row_count() == initial_rows - 1,
        "expected row count to decrease by 1 after deleting row 0",
    )?;

    // Stage 3 (Configure): run Linear Regression via Analyze dialog.
    let reg_id = run.run_analyze_entry("linear", "analyze.entry.fit.linear")?;

    // Stage 4 (Verify): match fresh headless engine Session executing the exact same sequence.
    let ref_rows_data: Vec<Vec<f64>> = (1..=initial_rows)
        .map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let fi = i as f64;
            vec![fi * 2.0, fi * 100.0]
        })
        .collect();
    run.verify_reference(
        ReferenceSpec::for_result(reg_id.clone(), move |sess| {
            sess.execute(
                "sheet.createData",
                json!({ "sheet_id": "ref-xy", "title": "Dose Series", "kind": "xy", "rows": initial_rows, "cols": initial_cols }),
            )
            .map_err(|e| e.to_string())?;
            sess.execute(
                "table.fillSeries",
                json!({
                    "sheet_id": "ref-xy",
                    "target": { "kind": "x_column" },
                    "start_row": 0,
                    "count": initial_rows,
                    "start_value": 1.0,
                    "step": 1.0,
                    "progression": "arithmetic"
                }),
            )
            .map_err(|e| e.to_string())?;
            sess.execute(
                "table.setCells",
                json!({
                    "sheet_id": "ref-xy",
                    "rows": ref_rows_data,
                    "start_row": 0,
                    "start_col": 0
                }),
            )
            .map_err(|e| e.to_string())?;
            sess.execute("table.deleteColumns", json!({ "sheet_id": "ref-xy", "col": 1 })).map_err(|e| e.to_string())?;
            sess.execute("table.reverseRows", json!({ "sheet_id": "ref-xy" })).map_err(|e| e.to_string())?;
            sess.execute("table.deleteRows", json!({ "sheet_id": "ref-xy", "rows": [0] })).map_err(|e| e.to_string())?;
            sess.execute("analysis.run", json!({ "sheet_id": "ref-reg", "source_sheet_id": "ref-xy", "kind": "linear_regression" }))
                .map_err(|e| e.to_string())?;
            Ok(())
        })
        .ref_result_id(curvebook_doc::SheetId::new("ref-reg"))
        .scalar("Slope", Some(0), 1e-9, 1e-9)
        .scalar("YIntercept", Some(0), 1e-9, 1e-9),
    )?;

    // Stage 5 (LiveEdit): edit Y[0] from 2*(initial_rows-1) -> 50 and assert live slope change.
    run.live_edit(LiveEditTarget::sheet_grid_cell(ds_id, 0, 0, 0, "50"), LiveEditExpectation::scalar_changed(reg_id, "Slope", Some(0), 0.1))?;

    run.finish()
}
