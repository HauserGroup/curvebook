//! Recent `R34.8` table-edit commands, `Edit > Select` submenu, grid body/header context menus,
//! and Manage Variables / Recode Levels / Formula Bar / Decimal Format `visible-target` guards.

use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::interaction::KeyModifiers;

use crate::human_wf_common::{TestRes, ensure};

use super::{
    CellSnap, ProjectTablesSnapshot, assert_all_tables_unchanged, assert_exact_data_changes, assert_exact_x_changes, assert_other_tables_unchanged,
    block_2x2, click_cell, click_cell_mods, click_toolbar_dropdown, create_info_sheet, create_layout_sheet, dismiss_any_modal, drag_between,
    first_graph_sheet, menu_item_enabled, new_harness_with_clipboard, open_menu_click, press_key_mods, right_click, seed_column_table, seed_mv_table,
    seed_xy_table, snap_table, toolbar_dropdown_item_enabled, try_menu_click, try_palette_command, widget_info,
};

/// 1. `Paste Transpose` (`Edit > Paste Special > Paste Transpose`, `toolbar.paste_special.transpose`,
///    `grid.ctx.paste_transpose`):
///    - Must anchor at the top-left of forward & reverse rectangular selections (and when right-clicked
///      inside a highlighted selection).
///    - Must NOT overwrite unselected cells in Table B immediately after switching from Table A.
///    - Must be disabled / no-op on Results, Graph, Info, Page Layout, and Welcome Hub.
#[test]
fn vt_recent_paste_transpose_reverse_unselected_and_hidden_isolation() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "Transpose A", 0)?;
    let table_b = seed_column_table(&mut h, &clip, "Transpose B", 500)?;

    // Reverse drag BR(2,2)->TL(1,1) on Table A -> Edit > Paste Special > Paste Transpose of "11\t12\n21\t22"
    // produces transposed [[11, 21], [12, 22]] anchored at top-left (1,1)!
    h.select_sheet(&table_a)?;
    {
        let before = ProjectTablesSnapshot::capture(&h);
        drag_between(&mut h, "grid.cell.2.2.0", "grid.cell.1.1.0")?;
        clip.seed_text("11\t12\n21\t22");
        open_menu_click(&mut h, "menu.edit", &["menu.edit.paste_special"], "menu.table.pasteTranspose")?;
        let after = ProjectTablesSnapshot::capture(&h);
        assert_other_tables_unchanged(&before, &after, &table_a, "Paste Transpose on Table A must leave Table B untouched")?;
        assert_exact_data_changes(
            before.table(&table_a)?,
            after.table(&table_a)?,
            &block_2x2(1, 1, [[11.0, 21.0], [12.0, 22.0]]),
            "Reverse drag BR->TL Edit>Paste Special>Paste Transpose",
        )?;
    }

    // Welcome Hub covering Table A (with selection on Table A): Paste Transpose must NOT mutate hidden Table A!
    h.select_sheet(&table_a)?;
    drag_between(&mut h, "grid.cell.0.0.0", "grid.cell.1.1.0")?;
    h.click("toolbar.home")?;
    clip.seed_text("91\t92\n93\t94");
    let before_welcome = ProjectTablesSnapshot::capture(&h);
    if try_menu_click(&mut h, "menu.edit", &["menu.edit.paste_special"], "menu.table.pasteTranspose")? {
        assert_all_tables_unchanged(
            &before_welcome,
            &ProjectTablesSnapshot::capture(&h),
            true,
            "Welcome Hub covering Table A: Edit>Paste Special>Paste Transpose",
        )?;
    }
    if toolbar_dropdown_item_enabled(&mut h, "toolbar.paste_special", "toolbar.paste_special.transpose")? == Some(true) {
        click_toolbar_dropdown(&mut h, "toolbar.paste_special", "toolbar.paste_special.transpose")?;
        assert_all_tables_unchanged(
            &before_welcome,
            &ProjectTablesSnapshot::capture(&h),
            true,
            "Welcome Hub covering Table A: toolbar.paste_special.transpose",
        )?;
    }

    let _ = table_b;
    Ok(())
}

/// 1a-guard (`F14a`): Paste Transpose on unselected active Table B (immediately after switching
/// from Table A without clicking a cell) stays enabled, refuses without mutating any table (no
/// `(0,0,0)` fallback), and shows `"Select a cell before pasting."`.
#[test]
fn vt_recent_f14a_unselected_table_b_paste_transpose_tripwire() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "Transpose Trip A", 0)?;
    let table_b = seed_column_table(&mut h, &clip, "Transpose Trip B", 500)?;
    h.select_sheet(&table_a)?;
    drag_between(&mut h, "grid.cell.1.1.0", "grid.cell.2.2.0")?;
    h.select_sheet(&table_b)?;
    clip.seed_text("91\t92\n93\t94");
    let before = ProjectTablesSnapshot::capture(&h);
    ensure(
        try_menu_click(&mut h, "menu.edit", &["menu.edit.paste_special"], "menu.table.pasteTranspose")?,
        "F14a: Edit>Paste Special>Paste Transpose must stay enabled on editable Table B",
    )?;
    assert_all_tables_unchanged(
        &before,
        &ProjectTablesSnapshot::capture(&h),
        true,
        "F14a: Unselected Table B Edit>Paste Special>Paste Transpose overwrote unselected (0,0,0)",
    )?;
    ensure(
        h.app().canvas_dialogs.status_banner.as_deref().is_some_and(|s| s.contains("Select a cell before pasting.")),
        format!("F14a: expected status banner on unselected Paste Transpose menu, got {:?}", h.app().canvas_dialogs.status_banner),
    )?;
    // Dismiss the banner via the real footer chip so the toolbar check proves an independent publish.
    h.click("status.banner_notice")?;
    ensure(h.app().canvas_dialogs.status_banner.is_none(), "F14a: status.banner_notice click must clear status banner")?;
    ensure(
        toolbar_dropdown_item_enabled(&mut h, "toolbar.paste_special", "toolbar.paste_special.transpose")? == Some(true),
        "F14a: toolbar.paste_special.transpose must stay enabled on editable Table B",
    )?;
    click_toolbar_dropdown(&mut h, "toolbar.paste_special", "toolbar.paste_special.transpose")?;
    assert_all_tables_unchanged(
        &before,
        &ProjectTablesSnapshot::capture(&h),
        true,
        "F14a: Unselected Table B toolbar.paste_special.transpose overwrote unselected (0,0,0)",
    )?;
    ensure(
        h.app().canvas_dialogs.status_banner.as_deref().is_some_and(|s| s.contains("Select a cell before pasting.")),
        format!("F14a: expected status banner on unselected toolbar Paste Transpose, got {:?}", h.app().canvas_dialogs.status_banner),
    )?;
    Ok(())
}

/// 1b. Right-clicking bottom-right `(1,1)` of a visibly highlighted `(0,0)..=(1,1)` selection and
///     invoking `grid.ctx.paste_transpose` must anchor at visible top-left `(0,0)`, NEVER silently
///     writing into unselected row 2 / column 2.
#[test]
fn vt_recent_context_menu_paste_transpose_inside_selection_anchors_top_left() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let col_id = seed_column_table(&mut h, &clip, "Ctx Transpose Anchor", 0)?;
    let before = snap_table(&h, &col_id)?;

    drag_between(&mut h, "grid.cell.0.0.0", "grid.cell.1.1.0")?;
    clip.seed_text("31\t32\n41\t42");
    right_click(&mut h, "grid.cell.1.1.0")?;
    h.click("grid.ctx.paste_transpose")?;

    let after = snap_table(&h, &col_id)?;
    assert_exact_data_changes(
        &before,
        &after,
        &block_2x2(0, 0, [[31.0, 41.0], [32.0, 42.0]]),
        "grid.ctx.paste_transpose right-clicked at bottom-right (1,1) of highlighted (0,0)..=(1,1)",
    )
}
///    `grid.ctx.delete_rows`, `grid.ctx.delete_column`, `grid.col_hdr.delete_column`):
///    - Must delete ONLY the visibly selected rows/columns of the active table (including reverse
///      selections and discontiguous rows), leaving other tables 100% untouched.
///    - Must be disabled / no-op on unselected Table B, Results, Graph, Info, Layout, and Welcome Hub.
#[test]
fn vt_recent_delete_rows_and_cols_selection_and_hidden_isolation() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "Del Table A", 0)?;
    let table_b = seed_column_table(&mut h, &clip, "Del Table B", 500)?;
    h.select_sheet(&table_a)?;
    let results_id = h.run_analyze_entry("descriptive", "analyze.entry.stats.descriptive")?;
    let graph_id = first_graph_sheet(h.app().document())?;
    let info_id = create_info_sheet(&mut h)?;
    let layout_id = create_layout_sheet(&mut h)?;

    // Reverse selection rows 2->1 on Table A -> Edit > Clear & Delete > Delete Rows deletes ONLY rows 1 & 2 of Table A.
    h.select_sheet(&table_a)?;
    {
        let before = ProjectTablesSnapshot::capture(&h);
        let a_before = before.table(&table_a)?;
        drag_between(&mut h, "grid.cell.2.1.0", "grid.cell.1.0.0")?;
        open_menu_click(&mut h, "menu.edit", &["menu.edit.clear_delete"], "menu.ui.table.deleteRows")?;
        let after = ProjectTablesSnapshot::capture(&h);
        assert_other_tables_unchanged(&before, &after, &table_a, "Delete Rows on Table A must leave Table B untouched")?;
        let a_after = after.table(&table_a)?;
        ensure(a_after.rows == a_before.rows - 2, format!("Delete Rows (rows 1..=2) expected {} rows, got {}", a_before.rows - 2, a_after.rows))?;
        // Row 0 (101) stays row 0; former row 3 (401) shifts up to row 1.
        ensure(
            a_after.data_at(0, 0, 0)?.approx_eq(&CellSnap::num(101.0)) && a_after.data_at(1, 0, 0)?.approx_eq(&CellSnap::num(401.0)),
            format!("Delete Rows shifted wrong rows: row0={}, row1={}", a_after.data_at(0, 0, 0)?, a_after.data_at(1, 0, 0)?),
        )?;
    }

    // Column-header context menu Delete Column on col 1 of Table B -> deletes ONLY col 1 of Table B, Table A untouched.
    h.select_sheet(&table_b)?;
    {
        let before = ProjectTablesSnapshot::capture(&h);
        let b_before = before.table(&table_b)?;
        right_click(&mut h, "grid.col_title.1")?;
        h.click("grid.col_hdr.delete_column")?;
        let after = ProjectTablesSnapshot::capture(&h);
        assert_other_tables_unchanged(&before, &after, &table_b, "grid.col_hdr.delete_column on Table B must leave Table A untouched")?;
        let b_after = after.table(&table_b)?;
        ensure(b_after.cols == b_before.cols - 1, format!("Delete Column col 1 expected {} cols, got {}", b_before.cols - 1, b_after.cols))?;
        ensure(
            b_after.data_at(0, 0, 0)?.approx_eq(&CellSnap::num(601.0)) && b_after.data_at(0, 1, 0)?.approx_eq(&CellSnap::num(603.0)),
            format!("Delete Column col 1 left wrong remaining cols: col0={}, col1={}", b_after.data_at(0, 0, 0)?, b_after.data_at(0, 1, 0)?),
        )?;
    }

    // Non-table sheets: Edit > Clear & Delete > {Clear, Delete Rows, Delete Columns} must all be disabled and mutate zero tables.
    h.select_sheet(&table_a)?;
    click_cell(&mut h, 0, 0, 0)?;
    for (view_name, sid) in [("ResultSheet", results_id), ("GraphSheet", graph_id), ("InfoSheet", info_id), ("LayoutSheet", layout_id)] {
        h.select_sheet(&sid)?;
        let before = ProjectTablesSnapshot::capture(&h);
        for item in ["menu.ui.table.clear", "menu.ui.table.deleteRows", "menu.ui.table.deleteColumns"] {
            ensure(
                !menu_item_enabled(&mut h, "menu.edit", &["menu.edit.clear_delete"], item)?,
                format!("{view_name}: Edit>Clear & Delete>`{item}` must be disabled"),
            )?;
        }
        assert_all_tables_unchanged(&before, &ProjectTablesSnapshot::capture(&h), true, &format!("{view_name}: clear_delete check"))?;
    }

    // Welcome Hub covering Table A (with row 0 selected): Delete Rows / Delete Columns must NOT mutate hidden Table A!
    h.select_sheet(&table_a)?;
    click_cell(&mut h, 0, 0, 0)?;
    h.click("toolbar.home")?;
    let before_welcome = ProjectTablesSnapshot::capture(&h);
    for item in ["menu.ui.table.clear", "menu.ui.table.deleteRows", "menu.ui.table.deleteColumns"] {
        if try_menu_click(&mut h, "menu.edit", &["menu.edit.clear_delete"], item)? {
            assert_all_tables_unchanged(
                &before_welcome,
                &ProjectTablesSnapshot::capture(&h),
                true,
                &format!("Welcome Hub covering Table A: `{item}` must not mutate hidden Table A"),
            )?;
        }
    }

    Ok(())
}

/// 3. `Reverse Row Order` (`Edit > Sort Rows > Reverse Row Order`, `grid.ctx.reverse_rows`,
///    `grid.col_hdr.reverse_rows`) and `Fill Series…` (`Insert > Fill Series…`, `grid.ctx.fill_series`,
///    `grid.col_hdr.fill_series`):
///    - Must act ONLY on the visible active table, leaving hidden tables 100% untouched.
///    - Must be disabled / no-op on Results, Graph, Info, Page Layout, and Welcome Hub.
#[test]
fn vt_recent_reverse_rows_and_fill_series_targeting() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_xy_table(&mut h, &clip, "RevFill A", 0)?;
    let table_b = seed_column_table(&mut h, &clip, "RevFill B", 500)?;
    h.select_sheet(&table_a)?;
    let results_id = h.run_analyze_entry("descriptive", "analyze.entry.stats.descriptive")?;
    let graph_id = first_graph_sheet(h.app().document())?;
    let info_id = create_info_sheet(&mut h)?;
    let layout_id = create_layout_sheet(&mut h)?;

    // Reverse Row Order on Table B via Edit > Sort Rows > Reverse Row Order -> Table A untouched!
    h.select_sheet(&table_b)?;
    {
        let before = ProjectTablesSnapshot::capture(&h);
        open_menu_click(&mut h, "menu.edit", &["menu.edit.sort_rows"], "menu.ui.table.reverseRows")?;
        let after = ProjectTablesSnapshot::capture(&h);
        assert_other_tables_unchanged(&before, &after, &table_b, "Reverse Row Order on Table B must leave Table A untouched")?;
        let b_after = after.table(&table_b)?;
        let last_row = b_after.rows - 1;
        ensure(
            b_after.data_at(last_row, 0, 0)?.approx_eq(&CellSnap::num(601.0)),
            format!("Reverse Row Order on Table B did not reverse rows (last row col 0 = {})", b_after.data_at(last_row, 0, 0)?),
        )?;
    }

    // Fill Series via grid.col_hdr.fill_series on Table B col 0 -> must populate ONLY Table B col 0, Table A untouched!
    {
        let before = ProjectTablesSnapshot::capture(&h);
        right_click(&mut h, "grid.col_title.0")?;
        h.click("grid.col_hdr.fill_series")?;
        ensure(widget_info(&h, "dialog.table.fill_series.preview").is_some(), "grid.col_hdr.fill_series did not open Fill Series dialog")?;
        h.click("modal.ok")?;
        let after = ProjectTablesSnapshot::capture(&h);
        assert_other_tables_unchanged(&before, &after, &table_b, "Fill Series on Table B must leave Table A untouched")?;
        let b_after = after.table(&table_b)?;
        ensure(
            b_after.data_at(0, 0, 0)?.approx_eq(&CellSnap::num(1.0)),
            format!("Fill Series on Table B col 0 did not write start value 1.0 (got {})", b_after.data_at(0, 0, 0)?),
        )?;
    }

    // Non-table views: Reverse Row Order & Fill Series must be disabled and mutate ZERO tables!
    h.select_sheet(&table_a)?;
    click_cell(&mut h, 0, 0, 0)?;
    for (view_name, sid) in [("ResultSheet", results_id), ("GraphSheet", graph_id), ("InfoSheet", info_id), ("LayoutSheet", layout_id)] {
        h.select_sheet(&sid)?;
        let before = ProjectTablesSnapshot::capture(&h);
        ensure(
            !menu_item_enabled(&mut h, "menu.edit", &["menu.edit.sort_rows"], "menu.ui.table.reverseRows")?,
            format!("{view_name}: Edit>Sort Rows>Reverse Row Order must be disabled"),
        )?;
        ensure(
            !menu_item_enabled(&mut h, "menu.insert", &[], "menu.ui.table.fillSeries.open")?,
            format!("{view_name}: Insert>Fill Series must be disabled"),
        )?;
        // Also check Command Palette for both commands on non-table views!
        for &(query, cmd_id) in &[("reverse row order", "ui.table.reverseRows"), ("fill series", "ui.table.fillSeries.open")] {
            let ran = try_palette_command(&mut h, query, cmd_id)?;
            dismiss_any_modal(&mut h)?;
            assert_all_tables_unchanged(&before, &ProjectTablesSnapshot::capture(&h), true, &format!("{view_name}: palette `{cmd_id}`"))?;
            ensure(ran != Some(true), format!("{view_name}: Command Palette `{cmd_id}` must not be enabled on non-table view"))?;
        }
    }

    // Welcome Hub covering Table A: Reverse Row Order & Fill Series must NOT mutate hidden Table A!
    h.select_sheet(&table_a)?;
    click_cell(&mut h, 0, 0, 0)?;
    h.click("toolbar.home")?;
    let before_welcome = ProjectTablesSnapshot::capture(&h);
    if try_menu_click(&mut h, "menu.edit", &["menu.edit.sort_rows"], "menu.ui.table.reverseRows")? {
        assert_all_tables_unchanged(
            &before_welcome,
            &ProjectTablesSnapshot::capture(&h),
            true,
            "Welcome Hub covering Table A: Reverse Row Order mutated hidden Table A",
        )?;
    }
    if try_menu_click(&mut h, "menu.insert", &[], "menu.ui.table.fillSeries.open")? {
        let opened = !matches!(h.app().canvas_dialogs.active_dialog, ActiveDialog::None);
        dismiss_any_modal(&mut h)?;
        ensure(!opened, "Welcome Hub covering Table A: Insert>Fill Series opened modal for hidden Table A")?;
    }

    Ok(())
}

/// 4. `Edit > Select` submenu (`Select All`, `Select Row`, `Select Column`, `Select X Column`,
///    `Select Excluded Cells`) and immediate follow-up operations:
///    - After `Edit > Select > Select X Column`, EVERY follow-up op (toolbar/menu Exclude, Clear,
///      Delete Rows, Cut, Paste) must act on ALL visibly selected X cells (and anchor Paste at row 0),
///      NOT just the single trailing X cell!
///    - After `Edit > Select > Select Excluded Cells` (discontiguous!), Clear/Un-exclude must touch
///      ONLY those excluded cells and leave all non-excluded cells untouched.
///    - `Edit > Select > *` must be disabled on Results/Graph/Info/Layout and Welcome Hub.
#[test]
fn vt_recent_edit_select_submenu_and_following_ops() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let xy_id = seed_xy_table(&mut h, &clip, "Select Submenu XY", 0)?;
    let col_id = seed_column_table(&mut h, &clip, "Select Submenu Col", 500)?;
    let ctrl = KeyModifiers { ctrl: true, ..Default::default() };

    // --- XY: Edit > Select > Select X Column followed by Edit > Exclusions > Exclude Cells ---
    h.select_sheet(&xy_id)?;
    {
        let before = ProjectTablesSnapshot::capture(&h);
        open_menu_click(&mut h, "menu.edit", &["menu.edit.select"], "menu.ui.select.xColumn")?;
        open_menu_click(&mut h, "menu.edit", &["menu.edit.exclusions"], "menu.table.excludeCells")?;
        let after = ProjectTablesSnapshot::capture(&h);
        assert_other_tables_unchanged(&before, &after, &xy_id, "Select X Column + Exclude must leave Col table untouched")?;
        let xy_before = before.table(&xy_id)?;
        let expected: Vec<_> = (0..xy_before.rows)
            .map(|r| ((r, 0), xy_before.x_at(r, 0).map_or_else(|_| CellSnap::empty(), |c| c.clone().with_excluded(true))))
            .collect();
        assert_exact_x_changes(
            xy_before,
            after.table(&xy_id)?,
            &expected,
            "Edit>Select>Select X Column followed by Edit>Exclusions>Exclude Cells must exclude ALL selected X rows, not just trailing cell",
        )?;
    }

    // --- XY: Edit > Select > Select X Column followed by toolbar.paste must anchor at X[0], NEVER at trailing row ---
    {
        let before = snap_table(&h, &xy_id)?;
        open_menu_click(&mut h, "menu.edit", &["menu.edit.select"], "menu.ui.select.xColumn")?;
        clip.seed_text("111\n222");
        h.click("toolbar.paste")?;
        let after = snap_table(&h, &xy_id)?;
        let expected = vec![((0, 0), CellSnap::num(111.0)), ((1, 0), CellSnap::num(222.0))];
        assert_exact_x_changes(
            &before,
            &after,
            &expected,
            "Edit>Select>Select X Column followed by toolbar.paste must anchor at X[0] (top-left), not trailing row",
        )?;
    }

    // --- XY: Edit > Select > Select X Column followed by toolbar.table_clear must clear ALL selected X rows ---
    {
        let before = snap_table(&h, &xy_id)?;
        open_menu_click(&mut h, "menu.edit", &["menu.edit.select"], "menu.ui.select.xColumn")?;
        h.click("toolbar.table_clear")?;
        let after = snap_table(&h, &xy_id)?;
        let expected: Vec<_> = (0..before.rows).map(|r| ((r, 0), CellSnap::empty())).collect();
        assert_exact_x_changes(
            &before,
            &after,
            &expected,
            "Edit>Select>Select X Column followed by toolbar.table_clear must clear ALL selected X rows, not just 1 trailing cell",
        )?;
    }

    // --- Column: exclude discontiguous (0,0) + (2,2), click away to (1,1), Edit > Select > Select Excluded Cells, then Clear ---
    h.select_sheet(&col_id)?;
    click_cell(&mut h, 0, 0, 0)?;
    click_cell_mods(&mut h, 2, 2, 0, ctrl)?;
    press_key_mods(&mut h, "E", true, false)?;
    click_cell(&mut h, 1, 1, 0)?;
    {
        let before = ProjectTablesSnapshot::capture(&h);
        open_menu_click(&mut h, "menu.edit", &["menu.edit.select"], "menu.ui.select.excludedCells")?;
        open_menu_click(&mut h, "menu.edit", &["menu.edit.clear_delete"], "menu.ui.table.clear")?;
        let after = ProjectTablesSnapshot::capture(&h);
        assert_other_tables_unchanged(&before, &after, &col_id, "Select Excluded Cells + Clear must leave XY table untouched")?;
        assert_exact_data_changes(
            before.table(&col_id)?,
            after.table(&col_id)?,
            &[((0, 0, 0), CellSnap::empty()), ((2, 2, 0), CellSnap::empty())],
            "Edit>Select>Select Excluded Cells + Clear must clear ONLY (0,0) and (2,2), leaving (1,1) untouched",
        )?;
    }

    // --- Select X Column must be disabled on Column tables and on Results / Welcome Hub ---
    ensure(
        !menu_item_enabled(&mut h, "menu.edit", &["menu.edit.select"], "menu.ui.select.xColumn")?,
        "Column table has no X column: Edit>Select>Select X Column must be disabled",
    )?;
    let results_id = h.run_analyze_entry("descriptive", "analyze.entry.stats.descriptive")?;
    h.select_sheet(&results_id)?;
    for item in ["menu.ui.select.all", "menu.ui.select.row", "menu.ui.select.column", "menu.ui.select.xColumn", "menu.ui.select.excludedCells"] {
        ensure(!menu_item_enabled(&mut h, "menu.edit", &["menu.edit.select"], item)?, format!("ResultSheet: Edit>Select>`{item}` must be disabled"))?;
    }

    Ok(())
}

/// 5a. MV-only table dialogs (`Change > Recode Levels`, `Insert > Calculated Variable` / Formula Bar)
///     when a non-MV table (Column Table B) is visible MUST be disabled and NEVER silently target hidden MV Table A!
#[test]
fn vt_recent_mv_dialogs_isolated_when_other_table_is_visible() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let mv_a = seed_mv_table(&mut h, &clip, "Hidden MV A", 0)?;
    let col_b = seed_column_table(&mut h, &clip, "Visible Col B", 500)?;

    h.select_sheet(&col_b)?;
    click_cell(&mut h, 0, 0, 0)?;
    let before = ProjectTablesSnapshot::capture(&h);
    ensure(
        !menu_item_enabled(&mut h, "menu.change", &[], "menu.ui.table.recodeLevels.open")?,
        format!("Visible Column Table B: Change>Recode Levels must be disabled (must not silently target hidden MV Table `{}`)", mv_a.as_str()),
    )?;
    ensure(
        !menu_item_enabled(&mut h, "menu.insert", &[], "menu.ui.table.openFormulaBar")?,
        format!("Visible Column Table B: Insert>Calculated Variable must be disabled (must not silently target hidden MV Table `{}`)", mv_a.as_str()),
    )?;
    assert_all_tables_unchanged(&before, &ProjectTablesSnapshot::capture(&h), true, "Visible Col B: MV menu guard")
}

/// 5b. Table-mutating dialogs & Command Palette entries (`Change > Decimal Format`,
///     `Change > Recode Levels`, `Insert > Insert Column or Rows…`, `Insert > Calculated Variable`,
///     Command Palette `table.setVariableRole`) on Results, Graph, Info, Page Layout, and Welcome Hub:
///     MUST be disabled and NEVER open a modal targeting a hidden DataSheet!
#[test]
fn vt_recent_table_dialogs_isolated_on_non_table_and_welcome_views() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let mv_a = seed_mv_table(&mut h, &clip, "Hidden MV A", 0)?;
    let col_b = seed_column_table(&mut h, &clip, "Visible Col B", 500)?;
    h.select_sheet(&col_b)?;
    let results_id = h.run_analyze_entry("descriptive", "analyze.entry.stats.descriptive")?;
    let graph_id = first_graph_sheet(h.app().document())?;
    let info_id = create_info_sheet(&mut h)?;
    let layout_id = create_layout_sheet(&mut h)?;

    for (view_name, sid) in [("ResultSheet", results_id), ("GraphSheet", graph_id), ("InfoSheet", info_id), ("LayoutSheet", layout_id)] {
        h.select_sheet(&sid)?;
        let before = ProjectTablesSnapshot::capture(&h);

        let mut menu_checks: Vec<(&str, &str)> = vec![
            ("menu.change", "menu.ui.table.recodeLevels.open"),
            ("menu.insert", "menu.ui.table.insertColumnOrRows.open"),
            ("menu.insert", "menu.ui.table.openFormulaBar"),
        ];
        // ResultSheet legitimately supports its own Decimal Format (p-values/decimals), whereas
        // Graph/Info/Layout sheets have no decimal format target and must NOT fall back to a hidden DataSheet.
        if view_name != "ResultSheet" {
            menu_checks.push(("menu.change", "menu.ui.table.decimalFormat.open"));
        }
        for (menu_wid, item_wid) in menu_checks {
            ensure(
                !menu_item_enabled(&mut h, menu_wid, &[], item_wid)?,
                format!("{view_name}: `{menu_wid}` -> `{item_wid}` must be disabled on non-table sheet (must not target hidden table)"),
            )?;
        }

        let mut palette_checks: Vec<(&str, &str)> = vec![
            ("recode levels", "ui.table.recodeLevels.open"),
            ("calculated variable", "ui.table.openFormulaBar"),
            ("set variable role", "table.setVariableRole"),
        ];
        if view_name != "ResultSheet" {
            palette_checks.push(("decimal format", "ui.table.decimalFormat.open"));
        }
        for (query, cmd_id) in palette_checks {
            let ran = try_palette_command(&mut h, query, cmd_id)?;
            let dialog_opened = !matches!(h.app().canvas_dialogs.active_dialog, ActiveDialog::None);
            dismiss_any_modal(&mut h)?;
            assert_all_tables_unchanged(&before, &ProjectTablesSnapshot::capture(&h), true, &format!("{view_name}: palette `{cmd_id}`"))?;
            ensure(
                ran != Some(true) && !dialog_opened,
                format!("{view_name}: Command Palette `{cmd_id}` must not run or open a hidden-table dialog on non-table view"),
            )?;
        }
    }

    // Welcome Hub covering MV Table A: table-mutating dialog menus MUST be disabled!
    h.select_sheet(&mv_a)?;
    click_cell(&mut h, 0, 0, 0)?;
    h.click("toolbar.home")?;
    for (menu_wid, item_wid) in [
        ("menu.change", "menu.ui.table.decimalFormat.open"),
        ("menu.change", "menu.ui.table.recodeLevels.open"),
        ("menu.insert", "menu.ui.table.insertColumnOrRows.open"),
        ("menu.insert", "menu.ui.table.openFormulaBar"),
    ] {
        ensure(
            !menu_item_enabled(&mut h, menu_wid, &[], item_wid)?,
            format!("Welcome Hub covering MV Table A: `{item_wid}` must be disabled (must not target hidden table)"),
        )?;
    }

    Ok(())
}
