#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::needless_pass_by_value)]

//! Five-stage human-path acceptance workflow covering:
//! - `Edit › Paste Special › Paste Transpose` automatic header-title propagation for row-oriented lab tables,
//! - `Edit › Select ▸` (`Select All`, `Select Row`, `Select Column`, `Select Excluded Cells`),
//! - `Manage Variables` `(blank)` summary row and unique-level count footer.

use std::sync::Arc;

use curvebook_tools::GridCellCoord;
use curvebook_ui_egui::os_integration::StubPlatformClipboardAdapter;
use serde_json::json;

use crate::human_wf_common::workflow_run::{LiveEditExpectation, LiveEditTarget, ReferenceSpec, WorkflowRun};
use crate::human_wf_common::{TestRes, ensure};

#[test]
fn human_wf_select_transpose_and_manage_vars_blank_footer() -> TestRes {
    let clip = Arc::new(StubPlatformClipboardAdapter::new());
    let mut run = WorkflowRun::start_with_clipboard("R34.8-Grid-UX", clip.clone());

    // Stage 1 (Create): Create a Column table via Welcome Hub.
    let col_ds_id = run.create_table_via_welcome("welcome.arch.column", "Lab Assay", &[])?;

    // Stage 2 (Enter): Paste Transpose a row-oriented lab table at (0, 0, 0) so column titles propagate,
    // then enter a fifth replicate in column 0 via keyboard grid entry.
    clip.seed_text("Control\t10.2\t11.4\t10.8\t11.0\nTreated\t18.5\t19.2\t18.8\t19.5");
    run.click("grid.cell.0.0.0")?;
    run.open_menu_and_click("menu.edit", &["menu.edit.paste_special"], "menu.table.pasteTranspose")?;
    {
        let ds = run.document().data_sheet(&col_ds_id).ok_or("missing Lab Assay sheet")?;
        ensure(
            ds.archetype.column_title(0) == Some("Control") && ds.archetype.column_title(1) == Some("Treated"),
            format!("expected transposed titles Control/Treated, got {:?}/{:?}", ds.archetype.column_title(0), ds.archetype.column_title(1)),
        )?;
    }
    run.enter_grid_cell(4, 0, 0, "10.9")?;
    run.enter_grid_cell(4, 1, 0, "19.0")?;

    // Exercise Edit > Select submenu: exclude one cell, select excluded cells, then un-exclude it.
    run.click("grid.cell.0.0.0")?;
    run.open_menu_and_click("menu.edit", &["menu.edit.exclusions"], "menu.table.excludeCells")?;
    run.click("grid.cell.1.1.0")?;
    run.open_menu_and_click("menu.edit", &["menu.edit.select"], "menu.ui.select.excludedCells")?;
    ensure(
        run.state().app.grid.selected_coords_for_sheet(&col_ds_id) == [GridCellCoord::new(0, 0, 0)],
        "Select Excluded Cells must highlight the excluded cell (0,0,0)",
    )?;
    run.open_menu_and_click("menu.edit", &["menu.edit.exclusions"], "menu.table.excludeCells")?;
    run.open_menu_and_click("menu.edit", &["menu.edit.select"], "menu.ui.select.row")?;
    run.open_menu_and_click("menu.edit", &["menu.edit.select"], "menu.ui.select.column")?;
    run.open_menu_and_click("menu.edit", &["menu.edit.select"], "menu.ui.select.all")?;

    // Stage 3 (Configure): Run Unpaired t-test through the rendered Analyze dialog.
    let rs_id = run.run_analyze_entry("t test", "analyze.entry.stats.two_group")?;

    // Stage 4 (Verify): Compare GUI result against a fresh headless Session oracle.
    let ref_ds = run.document().data_sheet(&col_ds_id).ok_or("missing ref Lab Assay")?.clone();
    let ref_ds_id = ref_ds.id.clone();
    run.verify_reference(
        ReferenceSpec::for_result(rs_id.clone(), move |sess| {
            sess.execute("analysis.run", json!({ "source_sheet_id": ref_ds_id.as_str(), "kind": "unpaired_t_test" })).map_err(|e| e.to_string())?;
            Ok(())
        })
        .with_reference_sheet(ref_ds)?
        .scalar("t", None, 1e-6, 1e-6)
        .scalar("PValue", None, 1e-6, 1e-6),
    )?;

    // Stage 5 (LiveEdit): Edit Treated row 0 and verify live recalculation updates the t-statistic.
    run.live_edit(LiveEditTarget::sheet_grid_cell(col_ds_id, 0, 1, 0, "26.5"), LiveEditExpectation::scalar_changed(rs_id, "t", None, 0.05))?;

    // Verify Manage Variables (blank) row + unique-level footer through real UI controls.
    run.open_menu_and_click("menu.insert", &[], "menu.sheet.createData")?;
    let mv_ds_id = run.create_table_via_welcome("welcome.arch.multiple_variables", "MV Blanks WF", &[])?;
    run.click("grid.cell.0.0.0")?;
    run.paste_clipboard("Vehicle\t10.0\nDrugA\t20.0\n\t15.0\nDrugB\t30.0\n\t12.0")?;
    run.click("mv_formula.role_badge.0")?;
    run.click("mv_formula.role_manage.0")?;
    let blank_label =
        run.frame_meta().find_by_widget_id("mv_formula.vars.level_blank").ok_or("missing mv_formula.vars.level_blank in workflow")?.label.clone();
    let footer_label =
        run.frame_meta().find_by_widget_id("mv_formula.vars.levels_footer").ok_or("missing mv_formula.vars.levels_footer in workflow")?.label.clone();
    let expected_blanks = run.document().data_sheet(&mv_ds_id).map_or(0, |ds| ds.archetype.row_count().saturating_sub(3));
    ensure(
        blank_label.contains("(blank)") && blank_label.contains(&format!("{expected_blanks} blank")),
        format!("unexpected blank row label `{blank_label}` (expected {expected_blanks} blank)"),
    )?;
    ensure(footer_label == format!("3 unique levels · {expected_blanks} blank"), format!("unexpected levels footer `{footer_label}`"))?;
    run.click("mv_formula.vars.close")?;
    run.finish()
}
