//! Core split-view, focus-transition, and pending-inline-edit `visible-target` guards.
//!
//! Kept strictly compatible with `8d4a55a43` (proving `CB-2088` and `CB-2117`) and `2b4a344b1`
//! (proving `CB-1819` and `CB-1963` in split context) as well as `HEAD`.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::needless_pass_by_value)]

use curvebook_doc::CellCoord;
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::egui_shell::center_stage::SplitPaneSlot;
use curvebook_ui_egui::interaction::KeyModifiers;
use egui::{Key, Modifiers};

use crate::human_wf_common::{TestRes, ensure};

use super::{
    DocSnap, Pane, assert_no_data_changed, assert_only_cells_changed, assert_other_tables_unchanged, assert_split_focus_coherent,
    assign_split_pane_sheet, click_menu_item_if_enabled, click_pane_body_center, click_pane_cell, click_pane_cell_mods, configure_split_pair,
    data_excluded, data_num, drag_pane_cells, entry_by_wid, new_split_harness, pane_widget_center, press_cmd_key, press_f6, press_key_plain,
    read_clip_text, right_click_pane_widget, setup_full_split_workspace, setup_two_xy_tables, start_pending_edit_in_pane, try_run_command_palette,
    x_num,
};

fn collect_check(failures: &mut Vec<String>, res: TestRes) {
    if let Err(err) = res {
        failures.push(err);
    }
}

fn finish_checks(failures: Vec<String>) -> TestRes {
    if failures.is_empty() { Ok(()) } else { Err(format!("{} violation(s):\n- {}", failures.len(), failures.join("\n- "))) }
}

/// 1A. Pending inline cell, X-cell, and title edits interrupted by `F6` / `Shift+F6` across
/// Primary->Secondary, Secondary->Primary, all 5 companion sheet kinds (Table B, Results, Graph,
/// Info, Page Layout), and same-table split (`Table A | Table A`).
///
/// Catches `CB-2088` on `8d4a55a43`.
#[test]
fn vt_split_pending_edit_f6_primary_secondary_and_same_table() -> TestRes {
    let (mut h, clip) = new_split_harness();
    let ws = setup_full_split_workspace(&mut h, &clip)?;

    // (a) Primary (Table A) -> F6 -> Secondary (Table B): Y-cell, X-cell, column title, row title.
    for (wid, draft, check_kind) in [
        ("grid.cell.0.0.0", "777", "y"),
        ("grid.xcell.0.0", "55", "x"),
        ("grid.col_title.0", "DoseA", "col_title"),
        ("grid.row_title.0", "RowAlpha", "row_title"),
    ] {
        configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;
        let before = DocSnap::capture(h.app().document());
        start_pending_edit_in_pane(&mut h, Pane::Primary, wid, draft)?;
        press_f6(&mut h, false);

        assert_other_tables_unchanged(h.app().document(), &before, &ws.table_a, &format!("F6 Primary->Secondary during `{wid}` edit"))?;
        ensure(
            h.app().egui_views.column_grid.inline_edit.is_none() && h.app().egui_views.center_stage.secondary_column_grid.inline_edit.is_none(),
            format!("F6 after `{wid}` edit left an inline editor open"),
        )?;
        let ds_a = h.app().document().data_sheet(&ws.table_a).ok_or("missing Table A")?;
        match check_kind {
            "y" => ensure(data_num(h.app().document(), &ws.table_a, 0, 0, 0) == Some(777.0), "F6 did not commit Y-cell draft 777 to Table A")?,
            "x" => ensure(x_num(h.app().document(), &ws.table_a, 0, 0) == Some(55.0), "F6 did not commit X-cell draft 55 to Table A")?,
            "col_title" => ensure(ds_a.archetype.column_title(0) == Some("DoseA"), "F6 did not commit column title draft to Table A")?,
            "row_title" => {
                let rt = match &ds_a.archetype {
                    curvebook_doc::TableArchetype::Xy(xy) => xy.row_titles.first().map(String::as_str),
                    _ => None,
                };
                ensure(rt == Some("RowAlpha"), format!("F6 did not commit row title draft to Table A (got {rt:?})"))?;
            }
            _ => {}
        }
        assert_split_focus_coherent(&h, &format!("after F6 from Primary `{wid}`"))?;
    }

    // Subsequent typing after F6: both WITHOUT clicking Pane 2 (must NEVER touch Table A!)
    // and AFTER clicking a cell in Pane 2 (must target Table B, never Table A!).
    configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;
    start_pending_edit_in_pane(&mut h, Pane::Primary, "grid.cell.1.1.0", "711")?;
    press_f6(&mut h, false);
    ensure(data_num(h.app().document(), &ws.table_a, 1, 1, 0) == Some(711.0), "pending edit 711 must commit to Table A on F6")?;
    let snap_immediate = DocSnap::capture(h.app().document());
    h.driver.type_text("666")?;
    press_key_plain(&mut h, Key::Enter);
    assert_other_tables_unchanged(
        h.app().document(),
        &snap_immediate,
        &ws.table_b,
        "typing immediately after F6 (without clicking Pane 2) must NEVER mutate Table A",
    )?;

    let snap_after_f6 = DocSnap::capture(h.app().document());
    click_pane_cell(&mut h, Pane::Secondary, 0, 0, 0)?;
    h.driver.type_text("888")?;
    press_key_plain(&mut h, Key::Enter);
    assert_only_cells_changed(
        h.app().document(),
        &snap_after_f6,
        &ws.table_b,
        &[(0, 0, 0)],
        "typing in Secondary after F6 must target only Table B",
    )?;
    ensure(data_num(h.app().document(), &ws.table_b, 0, 0, 0) == Some(888.0), "subsequent typing after F6 must write 888 into Table B(0,0)")?;

    // (b) Reverse direction: Secondary (Table B) -> Shift+F6 -> Primary (Table A).
    let before_rev = DocSnap::capture(h.app().document());
    start_pending_edit_in_pane(&mut h, Pane::Secondary, "grid.cell.1.0.0", "910")?;
    press_f6(&mut h, true);
    assert_only_cells_changed(h.app().document(), &before_rev, &ws.table_b, &[(1, 0, 0)], "Shift+F6 Secondary->Primary must commit only to Table B")?;
    ensure(data_num(h.app().document(), &ws.table_b, 1, 0, 0) == Some(910.0), "Shift+F6 must commit 910 to Table B(1,0)")?;
    ensure(
        h.app().egui_views.column_grid.inline_edit.is_none() && h.app().egui_views.center_stage.secondary_column_grid.inline_edit.is_none(),
        "Shift+F6 from Secondary left inline_edit open",
    )?;
    assert_split_focus_coherent(&h, "after Shift+F6 Secondary->Primary")?;

    // (c) Primary (Table A) -> F6 -> non-table companion panes (Results, Graph, Info, Layout).
    for (label, companion_id, draft, row) in [
        ("Results", ws.result_a.clone(), "601", 0usize),
        ("Graph", ws.graph_a.clone(), "602", 1usize),
        ("Info", ws.info_sheet.clone(), "603", 2usize),
        ("Layout", ws.layout_sheet.clone(), "604", 3usize),
    ] {
        configure_split_pair(&mut h, &ws.table_a, &companion_id, Pane::Primary)?;
        let before = DocSnap::capture(h.app().document());
        let wid = format!("grid.cell.{row}.2.0");
        start_pending_edit_in_pane(&mut h, Pane::Primary, &wid, draft)?;
        press_f6(&mut h, false);
        assert_only_cells_changed(
            h.app().document(),
            &before,
            &ws.table_a,
            &[(row, 2, 0)],
            &format!("F6 Primary(Table A)->Secondary({label}) pending edit"),
        )?;
        let expected: f64 = draft.parse().map_err(|_| "bad draft")?;
        ensure(
            data_num(h.app().document(), &ws.table_a, row, 2, 0) == Some(expected),
            format!("F6 to {label} must commit {draft} into Table A({row},2)"),
        )?;
        ensure(h.app().egui_views.column_grid.inline_edit.is_none(), format!("F6 to {label} left Primary inline_edit open"))?;
        assert_split_focus_coherent(&h, &format!("after F6 to {label}"))?;
    }

    // (d) Same-table split view (`Table A | Table A`): edit cell in Primary -> F6 -> edit different cell in Secondary.
    configure_split_pair(&mut h, &ws.table_a, &ws.table_a, Pane::Primary)?;
    let before_same = DocSnap::capture(h.app().document());
    start_pending_edit_in_pane(&mut h, Pane::Primary, "grid.cell.2.0.0", "520")?;
    press_f6(&mut h, false);
    assert_only_cells_changed(h.app().document(), &before_same, &ws.table_a, &[(2, 0, 0)], "F6 in Table A | Table A must commit only cell(2,0)")?;
    ensure(data_num(h.app().document(), &ws.table_a, 2, 0, 0) == Some(520.0), "Table A | Table A F6 must commit 520 to cell(2,0)")?;
    ensure(
        h.app().egui_views.column_grid.inline_edit.is_none() && h.app().egui_views.center_stage.secondary_column_grid.inline_edit.is_none(),
        "Table A | Table A F6 left an inline editor open",
    )?;
    let before_sec_same = DocSnap::capture(h.app().document());
    start_pending_edit_in_pane(&mut h, Pane::Secondary, "grid.cell.3.1.0", "531")?;
    press_f6(&mut h, true);
    assert_only_cells_changed(
        h.app().document(),
        &before_sec_same,
        &ws.table_a,
        &[(3, 1, 0)],
        "Shift+F6 from Secondary in Table A | Table A must commit only cell(3,1)",
    )?;
    ensure(data_num(h.app().document(), &ws.table_a, 3, 1, 0) == Some(531.0), "Table A | Table A Shift+F6 must commit 531 to cell(3,1)")?;

    Ok(())
}

/// 1B. Pending inline cell edit interrupted by pointer clicks into opposite pane, Navigator,
/// Linked Sheets, `split.swap`, and `split.close` (both Primary and Secondary directions).
#[test]
fn vt_split_pending_edit_pointer_clicks_and_nav_transitions() -> TestRes {
    let (mut h, clip) = new_split_harness();
    let ws = setup_full_split_workspace(&mut h, &clip)?;

    // (a) Pointer click directly into a cell in the opposite pane (both Primary->Secondary and Secondary->Primary).
    configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;
    let before_p2 = DocSnap::capture(h.app().document());
    start_pending_edit_in_pane(&mut h, Pane::Primary, "grid.cell.0.0.0", "301")?;
    click_pane_cell(&mut h, Pane::Secondary, 2, 2, 0)?;
    assert_only_cells_changed(h.app().document(), &before_p2, &ws.table_a, &[(0, 0, 0)], "clicking Pane 2 cell during Pane 1 edit")?;
    ensure(data_num(h.app().document(), &ws.table_a, 0, 0, 0) == Some(301.0), "Pane 1 draft 301 must commit to Table A when clicking Pane 2")?;
    assert_split_focus_coherent(&h, "after clicking Pane 2 cell during Pane 1 edit")?;

    let before_p1 = DocSnap::capture(h.app().document());
    start_pending_edit_in_pane(&mut h, Pane::Secondary, "grid.cell.2.2.0", "402")?;
    click_pane_cell(&mut h, Pane::Primary, 1, 1, 0)?;
    assert_only_cells_changed(h.app().document(), &before_p1, &ws.table_b, &[(2, 2, 0)], "clicking Pane 1 cell during Pane 2 edit")?;
    ensure(data_num(h.app().document(), &ws.table_b, 2, 2, 0) == Some(402.0), "Pane 2 draft 402 must commit to Table B when clicking Pane 1")?;
    assert_split_focus_coherent(&h, "after clicking Pane 1 cell during Pane 2 edit")?;

    // (b) Pointer click into Navigator (Table B, Results, Graph) while editing Table A.
    for (label, nav_target, row, draft) in [
        ("Navigator Table B", ws.table_b.clone(), 1usize, "311"),
        ("Navigator Results", ws.result_a.clone(), 2usize, "312"),
        ("Navigator Graph", ws.graph_a.clone(), 3usize, "313"),
    ] {
        configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;
        let before = DocSnap::capture(h.app().document());
        start_pending_edit_in_pane(&mut h, Pane::Primary, &format!("grid.cell.{row}.0.0"), draft)?;
        h.select_sheet(&nav_target)?;
        assert_only_cells_changed(h.app().document(), &before, &ws.table_a, &[(row, 0, 0)], &format!("clicking {label} during pending edit"))?;
        let exp: f64 = draft.parse().map_err(|_| "bad draft")?;
        ensure(data_num(h.app().document(), &ws.table_a, row, 0, 0) == Some(exp), format!("{label} click must commit {draft} to Table A"))?;
        ensure(h.app().egui_views.column_grid.inline_edit.is_none(), format!("{label} click left inline_edit open"))?;
    }

    // (c) Pointer click into Linked Sheets (`family.node.<Result>`) while editing Table A.
    configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;
    h.select_sheet(&ws.table_a)?;
    let fam_res_wid = format!("family.node.{}", ws.result_a.as_str());
    let before_fam = DocSnap::capture(h.app().document());
    start_pending_edit_in_pane(&mut h, Pane::Primary, "grid.cell.0.1.0", "321")?;
    h.click(&fam_res_wid)?;
    assert_only_cells_changed(h.app().document(), &before_fam, &ws.table_a, &[(0, 1, 0)], "clicking Linked Sheets during pending edit")?;
    ensure(data_num(h.app().document(), &ws.table_a, 0, 1, 0) == Some(321.0), "Linked Sheets click must commit 321 to Table A(0,1)")?;

    // (d) Split-swap (`split.swap`) and split-close (`split.close`) buttons while editing Table A.
    configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;
    let before_swap = DocSnap::capture(h.app().document());
    start_pending_edit_in_pane(&mut h, Pane::Primary, "grid.cell.1.1.0", "331")?;
    h.click("split.swap")?;
    assert_only_cells_changed(h.app().document(), &before_swap, &ws.table_a, &[(1, 1, 0)], "clicking split.swap during pending edit")?;
    ensure(data_num(h.app().document(), &ws.table_a, 1, 1, 0) == Some(331.0), "split.swap must commit 331 to Table A(1,1)")?;
    ensure(
        h.app().egui_views.column_grid.inline_edit.is_none() && h.app().egui_views.center_stage.secondary_column_grid.inline_edit.is_none(),
        "split.swap left inline_edit open",
    )?;

    configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;
    let before_close = DocSnap::capture(h.app().document());
    start_pending_edit_in_pane(&mut h, Pane::Primary, "grid.cell.2.1.0", "341")?;
    h.click("split.close")?;
    assert_only_cells_changed(h.app().document(), &before_close, &ws.table_a, &[(2, 1, 0)], "clicking split.close during pending edit")?;
    ensure(data_num(h.app().document(), &ws.table_a, 2, 1, 0) == Some(341.0), "split.close must commit 341 to Table A(2,1)")?;
    ensure(!h.app().split.enabled, "split.close must close split view")?;

    Ok(())
}

/// 1C. Pending inline cell edit interrupted by top toolbar buttons (Clear, Exclude, Paste, Cut,
/// Undo, Redo) and top menu bar items: the pending edit must commit BEFORE the toolbar/menu
/// command runs, never resurrecting stale draft text on top of Clear/Paste/Cut/Undo or
/// un-excluding a freshly excluded cell (checked independently so all violations surface).
#[test]
fn vt_split_pending_edit_toolbar_and_menu_ordering() -> TestRes {
    let (mut h, clip) = new_split_harness();
    let two = setup_two_xy_tables(&mut h, &clip)?;
    let mut failures = Vec::new();

    for (pane, own_id) in [(Pane::Primary, two.table_a.clone()), (Pane::Secondary, two.table_b.clone())] {
        let pl = pane.label();
        configure_split_pair(&mut h, &two.table_a, &two.table_b, pane)?;

        // Toolbar Clear during pending edit: cell must end up CLEARED (not resurrected to 351.0).
        let before_clear = DocSnap::capture(h.app().document());
        start_pending_edit_in_pane(&mut h, pane, "grid.cell.0.2.0", "351")?;
        h.click("toolbar.table_clear")?;
        collect_check(
            &mut failures,
            assert_only_cells_changed(h.app().document(), &before_clear, &own_id, &[(0, 2, 0)], &format!("{pl}: toolbar.table_clear")),
        );
        collect_check(
            &mut failures,
            ensure(
                data_num(h.app().document(), &own_id, 0, 2, 0).is_none(),
                format!(
                    "{pl}: clicking toolbar.table_clear during pending inline edit resurrected {:?} instead of clearing cell(0,2)",
                    data_num(h.app().document(), &own_id, 0, 2, 0)
                ),
            ),
        );

        // Toolbar Paste during pending edit: pasted 999.0 must win (not overwritten by stale draft 353.0).
        clip.seed_text("999");
        let before_paste = DocSnap::capture(h.app().document());
        start_pending_edit_in_pane(&mut h, pane, "grid.cell.2.2.0", "353")?;
        h.click("toolbar.paste")?;
        collect_check(
            &mut failures,
            assert_only_cells_changed(h.app().document(), &before_paste, &own_id, &[(2, 2, 0)], &format!("{pl}: toolbar.paste")),
        );
        collect_check(
            &mut failures,
            ensure(
                data_num(h.app().document(), &own_id, 2, 2, 0) == Some(999.0),
                format!(
                    "{pl}: clicking toolbar.paste during pending inline edit overwrote pasted 999.0 with {:?}",
                    data_num(h.app().document(), &own_id, 2, 2, 0)
                ),
            ),
        );

        // Toolbar Cut during pending edit: cell must end up CLEARED (not resurrected to 354.0).
        let before_cut = DocSnap::capture(h.app().document());
        start_pending_edit_in_pane(&mut h, pane, "grid.cell.3.2.0", "354")?;
        h.click("toolbar.cut")?;
        collect_check(
            &mut failures,
            assert_only_cells_changed(h.app().document(), &before_cut, &own_id, &[(3, 2, 0)], &format!("{pl}: toolbar.cut")),
        );
        collect_check(
            &mut failures,
            ensure(
                data_num(h.app().document(), &own_id, 3, 2, 0).is_none(),
                format!(
                    "{pl}: clicking toolbar.cut during pending inline edit resurrected {:?} instead of clearing cell(3,2)",
                    data_num(h.app().document(), &own_id, 3, 2, 0)
                ),
            ),
        );

        // Toolbar Exclude during pending edit: cell must end up EXCLUDED (not un-excluded by late setCell).
        let before_excl = DocSnap::capture(h.app().document());
        start_pending_edit_in_pane(&mut h, pane, "grid.cell.1.2.0", "352")?;
        h.click("toolbar.exclude")?;
        h.click("toolbar.exclude.cells")?;
        collect_check(
            &mut failures,
            assert_only_cells_changed(h.app().document(), &before_excl, &own_id, &[(1, 2, 0)], &format!("{pl}: toolbar.exclude")),
        );
        collect_check(
            &mut failures,
            ensure(
                data_excluded(h.app().document(), &own_id, 1, 2, 0),
                format!("{pl}: clicking toolbar.exclude -> Exclude Cells during pending inline edit failed to leave cell(1,2) excluded"),
            ),
        );

        // Toolbar Undo during pending edit: Undo must revert cell(0,0) back to prev_val (not undo an earlier
        // action and THEN commit 355.0 on top!).
        let prev_val = data_num(h.app().document(), &own_id, 0, 0, 0);
        let before_undo = DocSnap::capture(h.app().document());
        start_pending_edit_in_pane(&mut h, pane, "grid.cell.0.0.0", "355")?;
        h.click("toolbar.undo")?;
        collect_check(&mut failures, assert_other_tables_unchanged(h.app().document(), &before_undo, &own_id, &format!("{pl}: toolbar.undo")));
        collect_check(
            &mut failures,
            ensure(
                data_num(h.app().document(), &own_id, 0, 0, 0) == prev_val,
                format!(
                    "{pl}: clicking toolbar.undo during pending inline edit left {:?} instead of reverting to {prev_val:?}",
                    data_num(h.app().document(), &own_id, 0, 0, 0)
                ),
            ),
        );
        if entry_by_wid(&h, "toolbar.redo").is_some_and(|e| e.enabled) {
            h.click("toolbar.redo")?;
            collect_check(&mut failures, assert_other_tables_unchanged(h.app().document(), &before_undo, &own_id, &format!("{pl}: toolbar.redo")));
        }

        // Top menu bar Edit > Copy during pending edit: commits 360 to own table and never mutates other table.
        let before_menu = DocSnap::capture(h.app().document());
        start_pending_edit_in_pane(&mut h, pane, "grid.cell.0.0.0", "360")?;
        let _ = click_menu_item_if_enabled(&mut h, "menu.edit", &[], "menu.edit.copy")?;
        collect_check(
            &mut failures,
            assert_only_cells_changed(h.app().document(), &before_menu, &own_id, &[(0, 0, 0)], &format!("{pl}: Edit > Copy during edit")),
        );
        collect_check(
            &mut failures,
            ensure(
                data_num(h.app().document(), &own_id, 0, 0, 0) == Some(360.0),
                format!("{pl}: Edit > Copy during pending edit must commit 360.0, got {:?}", data_num(h.app().document(), &own_id, 0, 0, 0)),
            ),
        );
    }

    finish_checks(failures)
}

/// 1D. Shortcuts while an inline editor is active (`Escape`, `Enter`, `Tab`, `Ctrl+V`, `Ctrl+E`,
/// `Delete`) and opening modals (`Command Palette`, `Analyze`, `Preferences`, `Decimal Format`)
/// in BOTH Primary and Secondary split panes.
#[test]
fn vt_split_pending_edit_shortcuts_and_modals() -> TestRes {
    let (mut h, clip) = new_split_harness();
    let two = setup_two_xy_tables(&mut h, &clip)?;
    configure_split_pair(&mut h, &two.table_a, &two.table_b, Pane::Primary)?;

    for (pane, own_id, other_id) in
        [(Pane::Primary, two.table_a.clone(), two.table_b.clone()), (Pane::Secondary, two.table_b.clone(), two.table_a.clone())]
    {
        // Escape cancels draft without mutating either table.
        let before_esc = DocSnap::capture(h.app().document());
        start_pending_edit_in_pane(&mut h, pane, "grid.cell.0.0.0", "9991")?;
        press_key_plain(&mut h, Key::Escape);
        assert_no_data_changed(h.app().document(), &before_esc, &format!("Escape in {} pane inline edit", pane.label()))?;

        // Enter commits ONLY originating cell and stays in the same table.
        let before_enter = DocSnap::capture(h.app().document());
        start_pending_edit_in_pane(&mut h, pane, "grid.cell.0.0.0", "701")?;
        press_key_plain(&mut h, Key::Enter);
        assert_only_cells_changed(h.app().document(), &before_enter, &own_id, &[(0, 0, 0)], &format!("Enter in {} pane inline edit", pane.label()))?;
        ensure(data_num(h.app().document(), &own_id, 0, 0, 0) == Some(701.0), format!("Enter in {} pane must commit 701", pane.label()))?;

        // Tab commits ONLY originating cell and moves horizontally inside the same table.
        let before_tab = DocSnap::capture(h.app().document());
        start_pending_edit_in_pane(&mut h, pane, "grid.cell.0.1.0", "702")?;
        press_key_plain(&mut h, Key::Tab);
        assert_only_cells_changed(h.app().document(), &before_tab, &own_id, &[(0, 1, 0)], &format!("Tab in {} pane inline edit", pane.label()))?;
        ensure(data_num(h.app().document(), &own_id, 0, 1, 0) == Some(702.0), format!("Tab in {} pane must commit 702", pane.label()))?;

        // Delete / Backspace while inline editing edits the text buffer, NEVER clears other cells or the other table.
        let before_del = DocSnap::capture(h.app().document());
        start_pending_edit_in_pane(&mut h, pane, "grid.cell.1.0.0", "7035")?;
        press_key_plain(&mut h, Key::Backspace);
        press_key_plain(&mut h, Key::Delete);
        press_key_plain(&mut h, Key::Enter);
        assert_only_cells_changed(
            h.app().document(),
            &before_del,
            &own_id,
            &[(1, 0, 0)],
            &format!("Backspace/Delete inside {} pane inline edit", pane.label()),
        )?;
        ensure(
            data_num(h.app().document(), &own_id, 1, 0, 0) == Some(703.0),
            format!("Backspace inside {} pane inline edit should leave 703", pane.label()),
        )?;

        // Ctrl+E while inline editing must NEVER exclude the other table or unselected cells!
        let before_e = DocSnap::capture(h.app().document());
        start_pending_edit_in_pane(&mut h, pane, "grid.cell.1.1.0", "704")?;
        press_cmd_key(&mut h, Key::E);
        press_key_plain(&mut h, Key::Enter);
        assert_only_cells_changed(h.app().document(), &before_e, &own_id, &[(1, 1, 0)], &format!("Ctrl+E inside {} pane inline edit", pane.label()))?;
        ensure(!data_excluded(h.app().document(), &other_id, 1, 1, 0), format!("Ctrl+E in {} pane must never exclude other table", pane.label()))?;

        // Ctrl+V while inline editing must NEVER paste into the other table!
        clip.seed_text("808\t809\n818\t819");
        let before_v = DocSnap::capture(h.app().document());
        start_pending_edit_in_pane(&mut h, pane, "grid.cell.2.0.0", "705")?;
        press_cmd_key(&mut h, Key::V);
        press_key_plain(&mut h, Key::Escape);
        assert_other_tables_unchanged(h.app().document(), &before_v, &own_id, &format!("Ctrl+V inside {} pane inline edit", pane.label()))?;
    }

    // Opening modals while an inline edit is active (Command Palette, Analyze, Decimal Format, Preferences).
    configure_split_pair(&mut h, &two.table_a, &two.table_b, Pane::Primary)?;

    let before_pal = DocSnap::capture(h.app().document());
    start_pending_edit_in_pane(&mut h, Pane::Primary, "grid.cell.2.1.0", "711")?;
    h.click("toolbar.command_palette")?;
    ensure(entry_by_wid(&h, "palette.dialog").is_some(), "toolbar.command_palette must open Command Palette")?;
    press_key_plain(&mut h, Key::Escape);
    assert_only_cells_changed(h.app().document(), &before_pal, &two.table_a, &[(2, 1, 0)], "Command Palette opened during pending edit")?;
    ensure(data_num(h.app().document(), &two.table_a, 2, 1, 0) == Some(711.0), "pending edit 711 must commit to Table A when Command Palette opens")?;

    let before_an = DocSnap::capture(h.app().document());
    start_pending_edit_in_pane(&mut h, Pane::Primary, "grid.cell.2.2.0", "712")?;
    h.click("toolbar.analyze")?;
    ensure(!matches!(h.app().canvas_dialogs.active_dialog, ActiveDialog::None), "toolbar.analyze must open Analyze modal")?;
    h.click("modal.cancel")?;
    assert_only_cells_changed(h.app().document(), &before_an, &two.table_a, &[(2, 2, 0)], "Analyze modal opened during pending edit")?;
    ensure(data_num(h.app().document(), &two.table_a, 2, 2, 0) == Some(712.0), "pending edit 712 must commit to Table A when Analyze opens")?;

    let before_dec = DocSnap::capture(h.app().document());
    start_pending_edit_in_pane(&mut h, Pane::Primary, "grid.cell.3.0.0", "713")?;
    h.click("toolbar.decimal_format")?;
    press_key_plain(&mut h, Key::Escape);
    assert_only_cells_changed(h.app().document(), &before_dec, &two.table_a, &[(3, 0, 0)], "Decimal Format modal opened during pending edit")?;
    ensure(data_num(h.app().document(), &two.table_a, 3, 0, 0) == Some(713.0), "pending edit 713 must commit to Table A when Decimal Format opens")?;

    let before_pref = DocSnap::capture(h.app().document());
    start_pending_edit_in_pane(&mut h, Pane::Primary, "grid.cell.3.1.0", "714")?;
    let _ = click_menu_item_if_enabled(&mut h, "menu.edit", &[], "menu.app.preferences")?;
    press_key_plain(&mut h, Key::Escape);
    assert_only_cells_changed(h.app().document(), &before_pref, &two.table_a, &[(3, 1, 0)], "Preferences modal opened during pending edit")?;
    ensure(data_num(h.app().document(), &two.table_a, 3, 1, 0) == Some(714.0), "pending edit 714 must commit to Table A when Preferences opens")?;

    Ok(())
}

/// 2A. Cross-pane command targeting across `Table A | Table B`, `Table A | Results`,
/// `Table A | Graph`, `Table A | Info`, `Table A | Layout`, `Results | Table A`, and
/// `Table A | Table A` — with reverse selections, multi-range selections, `F6` AND pointer focus,
/// across shortcuts, toolbar, top menus, and Command Palette.
///
/// Catches `CB-1819` & `CB-1963` on `2b4a344b1` and `CB-2117` on `8d4a55a43`.
#[test]
fn vt_split_cross_pane_commands_and_non_table_isolation() -> TestRes {
    let (mut h, clip) = new_split_harness();
    let ws = setup_full_split_workspace(&mut h, &clip)?;

    // (a) Table A | Table B: reverse selection in Table A, F6 to Table B, reverse-drag Paste in Table B (`CB-1819`).
    configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;
    click_pane_cell(&mut h, Pane::Primary, 2, 2, 0)?;
    h.driver.press_egui_key(Key::ArrowUp, Modifiers::SHIFT);
    h.driver.press_egui_key(Key::ArrowLeft, Modifiers::SHIFT);

    press_f6(&mut h, false);
    drag_pane_cells(&mut h, Pane::Secondary, (2, 2, 0), (1, 1, 0))?;
    clip.seed_text("501\t502");
    let before_paste_b = DocSnap::capture(h.app().document());
    press_cmd_key(&mut h, Key::V);
    assert_only_cells_changed(
        h.app().document(),
        &before_paste_b,
        &ws.table_b,
        &[(1, 1, 0), (1, 2, 0)],
        "reverse-drag Ctrl+V in Secondary Table B must anchor at top-left (1,1) and leave Table A untouched",
    )?;
    ensure(
        data_num(h.app().document(), &ws.table_b, 1, 1, 0) == Some(501.0) && data_num(h.app().document(), &ws.table_b, 1, 2, 0) == Some(502.0),
        "reverse-drag Paste in Table B must write 501, 502 at (1,1) and (1,2)",
    )?;

    // Multi-range Ctrl+Click selection in Table B: Ctrl+E, Delete, toolbar Paste, Ctrl+X.
    click_pane_cell(&mut h, Pane::Secondary, 0, 0, 0)?;
    click_pane_cell_mods(&mut h, Pane::Secondary, 3, 2, 0, KeyModifiers { meta: true, ..Default::default() })?;
    let before_excl_b = DocSnap::capture(h.app().document());
    press_cmd_key(&mut h, Key::E);
    assert_only_cells_changed(
        h.app().document(),
        &before_excl_b,
        &ws.table_b,
        &[(0, 0, 0), (3, 2, 0)],
        "Ctrl+E on multi-range selection in Secondary Table B",
    )?;
    ensure(
        data_excluded(h.app().document(), &ws.table_b, 0, 0, 0) && data_excluded(h.app().document(), &ws.table_b, 3, 2, 0),
        "Ctrl+E must exclude both discontiguous selected cells in Table B",
    )?;

    let before_del_b = DocSnap::capture(h.app().document());
    press_key_plain(&mut h, Key::Delete);
    assert_only_cells_changed(
        h.app().document(),
        &before_del_b,
        &ws.table_b,
        &[(0, 0, 0), (3, 2, 0)],
        "Delete on discontiguous selection in Secondary Table B",
    )?;

    click_pane_cell(&mut h, Pane::Secondary, 0, 1, 0)?;
    clip.seed_text("611");
    let before_tb_paste = DocSnap::capture(h.app().document());
    h.click("toolbar.paste")?;
    assert_only_cells_changed(h.app().document(), &before_tb_paste, &ws.table_b, &[(0, 1, 0)], "toolbar.paste into focused Secondary Table B")?;
    ensure(data_num(h.app().document(), &ws.table_b, 0, 1, 0) == Some(611.0), "toolbar.paste must write 611 into Table B(0,1)")?;

    let before_cut_b = DocSnap::capture(h.app().document());
    press_cmd_key(&mut h, Key::X);
    assert_only_cells_changed(h.app().document(), &before_cut_b, &ws.table_b, &[(0, 1, 0)], "Ctrl+X in focused Secondary Table B")?;
    ensure(data_num(h.app().document(), &ws.table_b, 0, 1, 0).is_none(), "Ctrl+X must clear Table B(0,1)")?;

    // (b) Non-table focused pane while Table A sits in the unfocused pane WITH an active selection!
    let non_table_cases = [
        ("Table A | Results (F6)", ws.table_a.clone(), ws.result_a.clone(), Pane::Primary, Pane::Secondary, true),
        ("Table A | Results (click)", ws.table_a.clone(), ws.result_a.clone(), Pane::Primary, Pane::Secondary, false),
        ("Table A | Graph (F6)", ws.table_a.clone(), ws.graph_a.clone(), Pane::Primary, Pane::Secondary, true),
        ("Table A | Info (F6)", ws.table_a.clone(), ws.info_sheet.clone(), Pane::Primary, Pane::Secondary, true),
        ("Table A | Layout (F6)", ws.table_a.clone(), ws.layout_sheet.clone(), Pane::Primary, Pane::Secondary, true),
        ("Results | Table A (Shift+F6)", ws.result_a.clone(), ws.table_a.clone(), Pane::Secondary, Pane::Primary, true),
    ];

    for (label, prim_id, sec_id, table_pane, non_table_pane, use_f6) in non_table_cases {
        configure_split_pair(&mut h, &prim_id, &sec_id, table_pane)?;
        click_pane_cell(&mut h, table_pane, 0, 0, 0)?;
        h.driver.press_egui_key(Key::ArrowDown, Modifiers::SHIFT);

        if use_f6 {
            press_f6(&mut h, non_table_pane == Pane::Primary);
        } else {
            click_pane_body_center(&mut h, non_table_pane)?;
        }
        assert_split_focus_coherent(&h, &format!("{label}: after switching focus to non-table pane"))?;

        let non_table_id = match non_table_pane {
            Pane::Primary => &prim_id,
            Pane::Secondary => &sec_id,
        };
        let is_result_or_info = h.app().document().result_sheet(non_table_id).is_some() || h.app().document().info_sheet(non_table_id).is_some();

        // CB-1963: toolbar.paste MUST be disabled on ResultSheet and InfoSheet!
        if is_result_or_info {
            let paste_btn = entry_by_wid(&h, "toolbar.paste").ok_or("missing toolbar.paste")?;
            ensure(!paste_btn.enabled, format!("{label}: toolbar.paste must be disabled when focused on Result/Info sheet (CB-1963)"))?;
        }
        let clear_btn = entry_by_wid(&h, "toolbar.table_clear").ok_or("missing toolbar.table_clear")?;
        ensure(!clear_btn.enabled, format!("{label}: toolbar.table_clear must be disabled when focused on non-table pane"))?;

        let before = DocSnap::capture(h.app().document());
        clip.seed_text("9999\t8888\n7777\t6666");

        press_cmd_key(&mut h, Key::V);
        press_cmd_key(&mut h, Key::X);
        press_key_plain(&mut h, Key::Delete);
        press_key_plain(&mut h, Key::Backspace);
        press_cmd_key(&mut h, Key::E);
        assert_no_data_changed(h.app().document(), &before, &format!("{label}: keyboard shortcuts while non-table pane focused"))?;

        // Top menu Edit > Exclusions > Exclude Selected & Exclude with Reason (`CB-2117`!).
        let excl_clicked = click_menu_item_if_enabled(&mut h, "menu.edit", &["menu.edit.exclusions"], "menu.table.excludeCells")?;
        ensure(!excl_clicked, format!("{label}: Edit > Exclusions > Exclude Selected must be disabled when non-table pane is focused (CB-2117)"))?;
        let excl_reason_clicked = click_menu_item_if_enabled(&mut h, "menu.edit", &["menu.edit.exclusions"], "menu.ui.grid.excludeWithReason")?;
        ensure(
            !excl_reason_clicked,
            format!("{label}: Edit > Exclusions > Exclude with Reason must be disabled when non-table pane is focused (CB-2117)"),
        )?;
        assert_no_data_changed(h.app().document(), &before, &format!("{label}: Edit > Exclusions menu while non-table pane focused"))?;

        let cut_clicked = click_menu_item_if_enabled(&mut h, "menu.edit", &[], "menu.edit.cut")?;
        ensure(!cut_clicked, format!("{label}: Edit > Cut must be disabled when non-table pane is focused"))?;
        assert_no_data_changed(h.app().document(), &before, &format!("{label}: Edit > Cut menu while non-table pane focused"))?;

        let _ = try_run_command_palette(&mut h, "Exclude with Reason")?;
        if !matches!(h.app().canvas_dialogs.active_dialog, ActiveDialog::None) {
            let dlg = format!("{:?}", h.app().canvas_dialogs.active_dialog);
            press_key_plain(&mut h, Key::Escape);
            return Err(format!("{label}: Command Palette `Exclude with Reason` unexpectedly opened {dlg} targeting unfocused Table A (CB-2117)"));
        }
        assert_no_data_changed(h.app().document(), &before, &format!("{label}: Command Palette Exclude with Reason"))?;
    }

    Ok(())
}

/// 2B. Right-click context menu on BOTH the FOCUSED pane AND the UNFOCUSED pane in split view
/// (`Table A | Table B`, `Results | Table A`). Collects ALL sub-case failures so every broken
/// context-menu command (`Paste`, `Paste Transpose`, `Cut`, `Copy`, `Exclude`) is reported!
#[test]
fn vt_split_context_menu_focused_and_unfocused_pane() -> TestRes {
    let (mut h, clip) = new_split_harness();
    let ws = setup_full_split_workspace(&mut h, &clip)?;
    let mut failures = Vec::new();

    // (a) Focused pane context menu (`Table A | Table B`, Primary = Table A focused).
    configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;
    clip.seed_text("411");
    let before_foc_paste = DocSnap::capture(h.app().document());
    right_click_pane_widget(&mut h, Pane::Primary, "grid.cell.0.0.0")?;
    h.click("grid.ctx.paste")?;
    collect_check(
        &mut failures,
        assert_only_cells_changed(h.app().document(), &before_foc_paste, &ws.table_a, &[(0, 0, 0)], "focused Pane 1 ctx Paste"),
    );
    collect_check(
        &mut failures,
        ensure(data_num(h.app().document(), &ws.table_a, 0, 0, 0) == Some(411.0), "focused Pane 1 ctx Paste must write 411"),
    );

    let before_foc_excl = DocSnap::capture(h.app().document());
    right_click_pane_widget(&mut h, Pane::Primary, "grid.cell.0.1.0")?;
    h.click("grid.ctx.exclude")?;
    collect_check(
        &mut failures,
        assert_only_cells_changed(h.app().document(), &before_foc_excl, &ws.table_a, &[(0, 1, 0)], "focused Pane 1 ctx Exclude"),
    );
    collect_check(
        &mut failures,
        ensure(data_excluded(h.app().document(), &ws.table_a, 0, 1, 0), "focused Pane 1 ctx Exclude must exclude Table A(0,1)"),
    );

    // (b) UNFOCUSED pane context menu (`Table A | Table B`, Primary = Table A focused,
    // user right-clicks a cell in UNFOCUSED Secondary = Table B): test EVERY action independently!
    configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;

    // 1. Unfocused Pane 2 -> Right-click (1,1) -> Paste Here
    click_pane_cell(&mut h, Pane::Primary, 0, 0, 0)?;
    clip.seed_text("822");
    let before_unfoc_paste = DocSnap::capture(h.app().document());
    right_click_pane_widget(&mut h, Pane::Secondary, "grid.cell.1.1.0")?;
    h.click("grid.ctx.paste")?;
    collect_check(
        &mut failures,
        assert_only_cells_changed(
            h.app().document(),
            &before_unfoc_paste,
            &ws.table_b,
            &[(1, 1, 0)],
            "unfocused Secondary Table B(1,1) -> ctx Paste Here",
        ),
    );
    collect_check(
        &mut failures,
        ensure(
            data_num(h.app().document(), &ws.table_b, 1, 1, 0) == Some(822.0),
            format!(
                "unfocused Secondary Table B(1,1) -> ctx Paste Here must write 822 into Table B(1,1), got {:?}",
                data_num(h.app().document(), &ws.table_b, 1, 1, 0)
            ),
        ),
    );

    // 2. Unfocused Pane 2 -> Right-click (2,0) -> Paste Transpose
    click_pane_cell(&mut h, Pane::Primary, 0, 0, 0)?;
    clip.seed_text("831\t832");
    let before_unfoc_tr = DocSnap::capture(h.app().document());
    right_click_pane_widget(&mut h, Pane::Secondary, "grid.cell.2.0.0")?;
    h.click("grid.ctx.paste_transpose")?;
    collect_check(
        &mut failures,
        assert_only_cells_changed(
            h.app().document(),
            &before_unfoc_tr,
            &ws.table_b,
            &[(2, 0, 0), (3, 0, 0)],
            "unfocused Secondary Table B(2,0) -> ctx Paste Transpose",
        ),
    );
    collect_check(
        &mut failures,
        ensure(
            data_num(h.app().document(), &ws.table_b, 2, 0, 0) == Some(831.0) && data_num(h.app().document(), &ws.table_b, 3, 0, 0) == Some(832.0),
            format!(
                "unfocused Secondary Table B(2,0) -> ctx Paste Transpose must write 831/832 into Table B, got {:?}/{:?}",
                data_num(h.app().document(), &ws.table_b, 2, 0, 0),
                data_num(h.app().document(), &ws.table_b, 3, 0, 0),
            ),
        ),
    );

    // 3. Unfocused Pane 2 -> Right-click (1,2) -> Cut Selection
    click_pane_cell(&mut h, Pane::Primary, 0, 0, 0)?;
    let before_unfoc_cut = DocSnap::capture(h.app().document());
    right_click_pane_widget(&mut h, Pane::Secondary, "grid.cell.1.2.0")?;
    h.click("grid.ctx.cut")?;
    collect_check(
        &mut failures,
        assert_only_cells_changed(
            h.app().document(),
            &before_unfoc_cut,
            &ws.table_b,
            &[(1, 2, 0)],
            "unfocused Secondary Table B(1,2) -> ctx Cut Selection",
        ),
    );
    collect_check(
        &mut failures,
        ensure(
            data_num(h.app().document(), &ws.table_b, 1, 2, 0).is_none(),
            format!(
                "unfocused Secondary Table B(1,2) -> ctx Cut Selection must clear Table B(1,2), got {:?}",
                data_num(h.app().document(), &ws.table_b, 1, 2, 0)
            ),
        ),
    );

    // 4. Unfocused Pane 2 -> Right-click (0,2) -> Copy Selection
    click_pane_cell(&mut h, Pane::Primary, 0, 0, 0)?;
    let expected_b02 = h
        .app()
        .document()
        .data_sheet(&ws.table_b)
        .and_then(|d| d.cell(CellCoord::new(0, 2, 0)))
        .and_then(curvebook_doc::Cell::active_number)
        .ok_or("missing Table B(0,2)")?;
    clip.seed_text("SENTINEL");
    let before_unfoc_copy = DocSnap::capture(h.app().document());
    right_click_pane_widget(&mut h, Pane::Secondary, "grid.cell.0.2.0")?;
    h.click("grid.ctx.copy")?;
    collect_check(&mut failures, assert_no_data_changed(h.app().document(), &before_unfoc_copy, "unfocused Pane 2 ctx Copy"));
    let copied = read_clip_text(&clip);
    collect_check(
        &mut failures,
        ensure(
            copied.trim() == format!("{expected_b02}"),
            format!("unfocused Secondary Table B(0,2) -> ctx Copy must copy `{expected_b02}`, got `{copied}`"),
        ),
    );

    // 5. Unfocused Pane 2 -> Right-click (0,0) -> Exclude Selected
    click_pane_cell(&mut h, Pane::Primary, 0, 0, 0)?;
    let before_unfoc_excl = DocSnap::capture(h.app().document());
    right_click_pane_widget(&mut h, Pane::Secondary, "grid.cell.0.0.0")?;
    h.click("grid.ctx.exclude")?;
    collect_check(
        &mut failures,
        assert_only_cells_changed(
            h.app().document(),
            &before_unfoc_excl,
            &ws.table_b,
            &[(0, 0, 0)],
            "unfocused Secondary Table B(0,0) -> ctx Exclude",
        ),
    );
    collect_check(
        &mut failures,
        ensure(data_excluded(h.app().document(), &ws.table_b, 0, 0, 0), "unfocused Table B(0,0) ctx Exclude must exclude Table B(0,0)"),
    );

    // 6. `Results | Table A` (Primary = Results focused) -> Right-click UNFOCUSED Secondary Table A(3,1) -> Paste Here
    configure_split_pair(&mut h, &ws.result_a, &ws.table_a, Pane::Primary)?;
    clip.seed_text("844");
    let before_res_unfoc = DocSnap::capture(h.app().document());
    right_click_pane_widget(&mut h, Pane::Secondary, "grid.cell.3.1.0")?;
    h.click("grid.ctx.paste")?;
    collect_check(
        &mut failures,
        assert_only_cells_changed(
            h.app().document(),
            &before_res_unfoc,
            &ws.table_a,
            &[(3, 1, 0)],
            "Results | Table A unfocused Table A(3,1) -> ctx Paste Here",
        ),
    );
    collect_check(
        &mut failures,
        ensure(
            data_num(h.app().document(), &ws.table_a, 3, 1, 0) == Some(844.0),
            format!(
                "Results | Table A: unfocused Table A(3,1) -> ctx Paste Here must write 844 into Table A(3,1), got {:?}",
                data_num(h.app().document(), &ws.table_a, 3, 1, 0)
            ),
        ),
    );

    finish_checks(failures)
}

/// 2C. Swapping panes (`split.swap` AND `toolbar.split` -> `toolbar.split.preset.swap`),
/// changing a pane's sheet via header dropdown (`split.secondary_selector` including from
/// same-table `Table A | Table A`), and verifying toolbar commands never mutate the unfocused pane!
#[test]
fn vt_split_swap_and_dropdown_focus_coherence() -> TestRes {
    let (mut h, clip) = new_split_harness();
    let ws = setup_full_split_workspace(&mut h, &clip)?;
    let mut failures = Vec::new();

    // (a) Swap panes via `split.swap`: Table A (Primary, focused, cell(0,0) selected) | Table B (Secondary).
    // After Swap, focus MUST stay coherent AND toolbar.table_clear MUST NEVER mutate the unfocused pane!
    configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;
    click_pane_cell(&mut h, Pane::Primary, 0, 0, 0)?;
    h.click("split.swap")?;
    collect_check(&mut failures, assert_split_focus_coherent(&h, "after clicking split.swap"));
    let focused_after_swap = h
        .app()
        .split
        .focused_pane_sheet(h.app().document(), h.app().egui_views.center_stage.focused_split_pane == SplitPaneSlot::Secondary)
        .ok_or("missing focused sheet after swap")?;
    let before_swap_clear = DocSnap::capture(h.app().document());
    h.click("toolbar.table_clear")?;
    collect_check(
        &mut failures,
        assert_other_tables_unchanged(
            h.app().document(),
            &before_swap_clear,
            &focused_after_swap,
            "toolbar.table_clear after split.swap must NEVER mutate the unfocused pane",
        ),
    );

    // (b) Swap panes via `toolbar.split` -> `toolbar.split.preset.swap`: same focus-coherence & target check!
    configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;
    click_pane_cell(&mut h, Pane::Primary, 1, 0, 0)?;
    h.click("toolbar.split")?;
    h.click("toolbar.split.preset.swap")?;
    collect_check(&mut failures, assert_split_focus_coherent(&h, "after clicking toolbar.split.preset.swap"));
    let focused_after_tb_swap = h
        .app()
        .split
        .focused_pane_sheet(h.app().document(), h.app().egui_views.center_stage.focused_split_pane == SplitPaneSlot::Secondary)
        .ok_or("missing focused sheet after toolbar swap")?;
    let before_tb_swap_clear = DocSnap::capture(h.app().document());
    h.click("toolbar.table_clear")?;
    collect_check(
        &mut failures,
        assert_other_tables_unchanged(
            h.app().document(),
            &before_tb_swap_clear,
            &focused_after_tb_swap,
            "toolbar.table_clear after toolbar.split.preset.swap must NEVER mutate the unfocused pane",
        ),
    );

    // (c) Same-table split (`Table A | Table A`), Primary focused -> change UNFOCUSED Secondary
    // pane's sheet dropdown from Table A to Table B!
    configure_split_pair(&mut h, &ws.table_a, &ws.table_a, Pane::Primary)?;
    click_pane_cell(&mut h, Pane::Primary, 1, 1, 0)?;
    assign_split_pane_sheet(&mut h, Pane::Secondary, &ws.table_b)?;
    collect_check(&mut failures, assert_split_focus_coherent(&h, "changing unfocused Secondary dropdown in Table A | Table A -> Table A | Table B"));

    // (d) Changing focused Secondary pane from Table B to Results: stale selection must not allow mutating any table.
    configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Secondary)?;
    click_pane_cell(&mut h, Pane::Secondary, 0, 0, 0)?;
    assign_split_pane_sheet(&mut h, Pane::Secondary, &ws.result_a)?;
    collect_check(&mut failures, assert_split_focus_coherent(&h, "switching focused Secondary pane Table B -> Results"));
    let before_res = DocSnap::capture(h.app().document());
    clip.seed_text("9999");
    press_cmd_key(&mut h, Key::V);
    press_key_plain(&mut h, Key::Delete);
    press_cmd_key(&mut h, Key::E);
    collect_check(
        &mut failures,
        assert_no_data_changed(h.app().document(), &before_res, "commands after switching focused Secondary pane to Results"),
    );

    finish_checks(failures)
}

/// 2D. Closing split view (`split.close` AND `split.header.close.primary`) after selecting cells in
/// the other pane leaves zero stale selection leaking onto the hidden or remaining visible table.
#[test]
fn vt_split_close_no_stale_selection_leak() -> TestRes {
    let (mut h, clip) = new_split_harness();
    let ws = setup_full_split_workspace(&mut h, &clip)?;

    for close_wid in ["split.close", "split.header.close.primary"] {
        configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;
        click_pane_cell(&mut h, Pane::Primary, 2, 2, 0)?;
        press_f6(&mut h, false);
        ensure(h.app().document().active_sheet_id.as_ref() == Some(&ws.table_b), format!("F6 must activate Table B before `{close_wid}`"))?;
        let _pos = pane_widget_center(&h, if close_wid == "split.close" { Pane::Secondary } else { Pane::Primary }, close_wid)?;
        h.click(close_wid)?;
        ensure(!h.app().split.enabled, format!("`{close_wid}` must disable split view"))?;
        ensure(
            h.app().document().active_sheet_id.as_ref() == Some(&ws.table_b),
            format!("`{close_wid}` must leave Table B as the sole visible sheet"),
        )?;
        let before_closed = DocSnap::capture(h.app().document());
        press_key_plain(&mut h, Key::Delete);
        press_cmd_key(&mut h, Key::E);
        if entry_by_wid(&h, "toolbar.table_clear").is_some_and(|e| e.enabled) {
            h.click("toolbar.table_clear")?;
        }
        assert_other_tables_unchanged(
            h.app().document(),
            &before_closed,
            &ws.table_b,
            &format!("commands after closing split view via `{close_wid}` must NEVER mutate hidden Table A"),
        )?;
    }

    Ok(())
}
