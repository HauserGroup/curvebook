//! Step 5 Round-2 Lane A human-path `visible-target` guards (`F16`, `F17`, `F19`, `F21`, `F25`, `F28`).
//!
//! Strictly drives every scenario through real pointer, keyboard, clipboard, toolbar, menu bar,
//! and inspector interactions via [`EguiWfHarness`] with zero state-mutation bypasses.

use curvebook_doc::CellValue;
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::egui_shell::center_stage::SplitPaneSlot;
use egui::{Key, Modifiers, Pos2};

use crate::human_wf_common::{EguiWfHarness, TestRes, ensure};

use super::{
    CellSnap, ProjectTablesSnapshot, TableSnapshot, assert_all_tables_unchanged, assert_exact_data_changes, click_x_cell, new_harness_with_clipboard,
    open_menu_click, press_escape, press_key_mods, seed_column_table, seed_mv_table, seed_xy_table, widget_info,
};

fn table_snapshot(h: &EguiWfHarness, sid: &curvebook_doc::SheetId) -> Result<TableSnapshot, String> {
    let ds = h.app().document().data_sheet(sid).ok_or_else(|| format!("missing data sheet `{}`", sid.as_str()))?;
    Ok(TableSnapshot::capture(ds))
}

fn pane_widget_center(h: &EguiWfHarness, pane_wid: &str, target_wid: &str) -> Result<Pos2, String> {
    let entries = &h.driver.frame_meta().entries;
    let pane_rect = entries
        .iter()
        .find(|e| e.widget_id == pane_wid && e.clipped_rect.is_positive())
        .map(|e| e.clipped_rect)
        .ok_or_else(|| format!("missing split pane `{pane_wid}`"))?;
    entries
        .iter()
        .find(|e| e.widget_id == target_wid && e.clipped_rect.is_positive() && pane_rect.contains(e.clipped_rect.center()))
        .map(|e| e.clipped_rect.center())
        .ok_or_else(|| format!("missing widget `{target_wid}` inside `{pane_wid}`"))
}

fn click_cell_in_pane(h: &mut EguiWfHarness, pane_wid: &str, cell_wid: &str) -> TestRes {
    h.driver.advance_time(0.6);
    let pos = pane_widget_center(h, pane_wid, cell_wid)?;
    h.driver.click_at(pos)
}

/// F16: Moving an XY table from Primary (where an X cell was selected) to Secondary via split swap
/// and selecting a Y cell in Secondary MUST exclude ONLY the visibly selected Y cell when
/// `Exclude with Reason` commits — NEVER the stale Primary-pane X cell from `ctx.data`.
/// Also verifies `Cmd+Shift+E` on an unselected DataSheet does not open `ExcludeWithReason`.
#[test]
fn vt_round2_f16_xy_exclude_with_reason_after_pane_swap_targets_selected_y_cell() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let xy_id = seed_xy_table(&mut h, &clip, "F16 XY Table", 0)?;
    let col_id = seed_column_table(&mut h, &clip, "F16 Col Table", 400)?;

    // Select X cell (0, 0) on XY in Primary view (populates Primary pane aux cache for XY).
    h.select_sheet(&xy_id)?;
    click_x_cell(&mut h, 0, 0)?;

    // Enable Split Two-Up (XY in Primary, Col in Secondary), then swap so XY moves to Secondary.
    h.click("toolbar.split")?;
    h.click("toolbar.split.preset.two_up")?;
    ensure(h.app().split.enabled, "F16: toolbar.split -> two_up did not enable split")?;
    h.click("split.swap")?;
    let (_, sec_sheet) = h.app().split.resolve_pane_sheets(h.app().document());
    ensure(sec_sheet.as_ref() == Some(&xy_id), format!("F16: expected XY in Secondary after swap, got {sec_sheet:?}"))?;

    // Select Y cell (2, 0, 0) on XY inside Secondary pane.
    click_cell_in_pane(&mut h, "center.pane.secondary", "grid.cell.2.0.0")?;
    let before_xy = table_snapshot(&h, &xy_id)?;
    let before_col = table_snapshot(&h, &col_id)?;
    let expected_y = before_xy.data_at(2, 0, 0)?.clone().with_excluded(true);

    // Invoke Exclude with Reason via Cmd+Shift+E and confirm modal.
    press_key_mods(&mut h, "E", true, true)?;
    ensure(
        matches!(h.app().canvas_dialogs.active_dialog, ActiveDialog::ExcludeWithReason { .. }),
        "F16: Cmd+Shift+E with selected Y cell must open ExcludeWithReason modal",
    )?;
    h.click("exclude.preset.0")?;
    h.click("modal.ok")?;

    let after_xy = table_snapshot(&h, &xy_id)?;
    let after_col = table_snapshot(&h, &col_id)?;
    assert_exact_data_changes(&before_xy, &after_xy, &[((2, 0, 0), expected_y)], "F16: Exclude with Reason after pane swap")?;
    ensure(!after_xy.x_at(0, 0)?.excluded, "F16: stale Primary X cell (0,0) must NOT be excluded when Secondary Y cell (2,0,0) was selected")?;
    assert_exact_data_changes(&before_col, &after_col, &[], "F16: Primary Col table must stay untouched")?;

    // Close split, switch to Col table (zero cells selected on Col), and verify Cmd+Shift+E does not open modal.
    h.click("split.close")?;
    h.select_sheet(&col_id)?;
    press_key_mods(&mut h, "E", true, true)?;
    ensure(
        matches!(h.app().canvas_dialogs.active_dialog, ActiveDialog::None),
        "F16: Cmd+Shift+E on unselected table must not open ExcludeWithReason modal",
    )
}

/// F17: Switching split presets (`Data + Results`) and closing split (`Single View` / `split.close`)
/// MUST reconcile `focused_split_pane` with `doc.active_sheet_id` so the focused pane ALWAYS matches
/// the active sheet.
#[test]
fn vt_round2_f17_split_presets_and_close_keep_focused_pane_and_active_sheet_synced() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "F17 Table A", 0)?;
    let _table_b = seed_column_table(&mut h, &clip, "F17 Table B", 500)?;
    h.select_sheet(&table_a)?;
    let _results_id = h.run_analyze_entry("descriptive", "analyze.entry.stats.descriptive")?;

    // Open Split Two-Up and focus Secondary pane (`Table B`).
    h.select_sheet(&table_a)?;
    h.click("toolbar.split")?;
    h.click("toolbar.split.preset.two_up")?;
    click_cell_in_pane(&mut h, "center.pane.secondary", "grid.cell.0.0.0")?;
    ensure(h.driver.state().views.center_stage.focused_split_pane == SplitPaneSlot::Secondary, "F17 setup: expected Secondary pane focused")?;

    // Switch to `Data + Results` preset while Secondary was focused: focused pane sheet MUST equal doc.active_sheet_id!
    h.click("toolbar.split")?;
    h.click("toolbar.split.preset.data_results")?;
    let sec_focused = h.driver.state().views.center_stage.focused_split_pane == SplitPaneSlot::Secondary;
    let focused_sheet = h.app().split.focused_pane_sheet(h.app().document(), sec_focused);
    ensure(
        focused_sheet == h.app().document().active_sheet_id,
        format!(
            "F17: Data+Results preset desynced focused pane {:?} ({:?}) from active_sheet_id {:?}",
            h.driver.state().views.center_stage.focused_split_pane,
            focused_sheet,
            h.app().document().active_sheet_id,
        ),
    )?;

    // Focus Secondary again via F6, then close split via `toolbar.split` -> `Single View`: focused_split_pane MUST reset to Primary!
    h.driver.press_egui_key(Key::F6, Modifiers::NONE);
    ensure(h.driver.state().views.center_stage.focused_split_pane == SplitPaneSlot::Secondary, "F17: F6 from Primary must focus Secondary")?;
    h.click("toolbar.split")?;
    h.click("toolbar.split.preset.single")?;
    ensure(!h.app().split.enabled, "F17: Single View preset must disable split")?;
    ensure(
        h.driver.state().views.center_stage.focused_split_pane == SplitPaneSlot::Primary,
        format!("F17: closing split must reset focused_split_pane to Primary, got {:?}", h.driver.state().views.center_stage.focused_split_pane),
    )
}

/// F19: A pending grid inline edit MUST commit BEFORE Trailing Studio (Inspector `Exclude`) runs,
/// and a pending Secondary-pane inline edit MUST commit to the Secondary table (never Primary) when
/// switching panes via `Shift+F6`.
#[test]
fn vt_round2_f19_pending_inline_edit_commits_before_inspector_exclude_and_secondary_f6_switch() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "F19 Table A", 0)?;
    let table_b = seed_column_table(&mut h, &clip, "F19 Table B", 500)?;

    // 1. Open Inspector, click Table A cell (0,0,0), type "999" WITHOUT pressing Enter, then click Inspector Exclude!
    h.select_sheet(&table_a)?;
    if widget_info(&h, "inspector.table.exclude_subset").is_none() {
        open_menu_click(&mut h, "menu.view", &[], "menu.ui.inspector.toggle")?;
    }
    h.driver.advance_time(0.6);
    h.click("grid.cell.0.0.0")?;
    h.driver.type_text("999")?;
    ensure(h.driver.state().views.column_grid.inline_edit.is_some(), "F19 part 1: expected pending inline edit open on Table A")?;
    let before_a = table_snapshot(&h, &table_a)?;
    let before_b = table_snapshot(&h, &table_b)?;

    h.click("inspector.table.exclude_subset")?;
    let after_a = table_snapshot(&h, &table_a)?;
    let after_b = table_snapshot(&h, &table_b)?;
    assert_exact_data_changes(
        &before_a,
        &after_a,
        &[((0, 0, 0), CellSnap::ex_num(999.0))],
        "F19 part 1: pending inline edit '999' must commit BEFORE Inspector Exclude",
    )?;
    assert_exact_data_changes(&before_b, &after_b, &[], "F19 part 1: hidden Table B must stay untouched")?;

    // 2. Open Split Two-Up (Table A | Table B), start inline edit "777" in Secondary Table B cell (1,0,0), then Shift+F6 to Primary!
    h.click("toolbar.split")?;
    h.click("toolbar.split.preset.two_up")?;
    click_cell_in_pane(&mut h, "center.pane.secondary", "grid.cell.1.0.0")?;
    h.driver.type_text("777")?;
    ensure(
        h.driver.state().views.center_stage.secondary_column_grid.inline_edit.is_some(),
        "F19 part 2: expected pending inline edit open in Secondary Table B",
    )?;
    let before_a2 = table_snapshot(&h, &table_a)?;
    let before_b2 = table_snapshot(&h, &table_b)?;

    h.driver.press_egui_key(Key::F6, Modifiers::SHIFT);
    ensure(h.driver.state().views.center_stage.focused_split_pane == SplitPaneSlot::Primary, "F19 part 2: Shift+F6 must focus Primary pane")?;
    let after_a2 = table_snapshot(&h, &table_a)?;
    let after_b2 = table_snapshot(&h, &table_b)?;
    assert_exact_data_changes(&before_a2, &after_a2, &[], "F19 part 2: Primary Table A must stay untouched on Secondary Shift+F6 commit")?;
    assert_exact_data_changes(
        &before_b2,
        &after_b2,
        &[((1, 0, 0), CellSnap { value: CellValue::from_finite_or_empty(777.0), excluded: false })],
        "F19 part 2: Secondary Table B pending inline edit '777' must commit to Table B on Shift+F6",
    )
}

/// F21 & F25: Undo/Redo shortcuts (`Cmd+Z`, `Cmd+Shift+Z`, `Ctrl+Y`) MUST NOT fire behind Welcome Hub
/// or Gallery overlays, and `Alt+Cmd+V` (`Paste Graph Style`) MUST NOT mutate a hidden GraphSheet while
/// a DataSheet is active.
#[test]
fn vt_round2_f21_f25_undo_redo_and_graph_style_shortcuts_blocked_on_overlays_and_tables() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "F25 Table A", 0)?;
    h.driver.advance_time(0.6);
    h.click("grid.cell.0.0.0")?;
    h.driver.type_text("444")?;
    h.driver.press_egui_key(Key::Enter, Modifiers::NONE);
    ensure(h.app().session().undo_depth() > 0, "F25 setup: expected undo entry after cell edit")?;

    // Welcome Hub covering Table A: Cmd+Z / Cmd+Shift+Z / Ctrl+Y MUST be blocked.
    h.click("toolbar.home")?;
    ensure(h.driver.state().views.launcher_open, "F25: expected Welcome Hub launcher open")?;
    let before_welcome = ProjectTablesSnapshot::capture(&h);
    let undo_before = h.app().session().undo_depth();
    let redo_before = h.app().session().redo_depth();

    h.driver.press_egui_key(Key::Z, Modifiers::COMMAND);
    h.driver.press_egui_key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    h.driver.press_egui_key(Key::Y, Modifiers::CTRL);
    assert_all_tables_unchanged(&before_welcome, &ProjectTablesSnapshot::capture(&h), true, "F25: Welcome Hub Undo/Redo shortcuts")?;
    ensure(
        h.app().session().undo_depth() == undo_before && h.app().session().redo_depth() == redo_before,
        "F25: Welcome Hub must not shift undo/redo stack",
    )?;

    // Switch back to Table A and open Gallery overlay: Cmd+Z / Cmd+Shift+Z / Ctrl+Y MUST be blocked.
    h.select_sheet(&table_a)?;
    open_menu_click(&mut h, "menu.view", &[], "menu.ui.gallery.toggle")?;
    let before_gallery = ProjectTablesSnapshot::capture(&h);
    h.driver.press_egui_key(Key::Z, Modifiers::COMMAND);
    h.driver.press_egui_key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    h.driver.press_egui_key(Key::Y, Modifiers::CTRL);
    assert_all_tables_unchanged(&before_gallery, &ProjectTablesSnapshot::capture(&h), true, "F25: Gallery Undo/Redo shortcuts")?;

    // Return to Table A: Alt+Cmd+V (Paste Graph Style) MUST NOT mutate hidden GraphSheet or push undo entry.
    h.select_sheet(&table_a)?;
    let before_style = ProjectTablesSnapshot::capture(&h);
    let graph_before = h.app().document().graph_sheets.clone();
    h.driver.press_egui_key(Key::V, Modifiers::COMMAND | Modifiers::ALT);
    assert_all_tables_unchanged(&before_style, &ProjectTablesSnapshot::capture(&h), true, "F21: Alt+Cmd+V on DataSheet")?;
    ensure(h.app().document().graph_sheets == graph_before, "F21: Alt+Cmd+V on DataSheet must not mutate hidden GraphSheets")
}

/// F28: In split view (`Table A | Table B`) with Secondary (`Table B`) focused, `Cmd+F` Find
/// highlights ONLY `secondary_column_grid.active_find_matches` (NEVER `column_grid.active_find_matches`),
/// and closing Find clears both panes.
#[test]
fn vt_round2_f28_split_find_bar_highlights_focused_secondary_pane_not_primary() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "F28 Table A", 0)?;
    let _table_b = seed_column_table(&mut h, &clip, "F28 Table B", 500)?;
    h.select_sheet(&table_a)?;

    h.click("toolbar.split")?;
    h.click("toolbar.split.preset.two_up")?;
    click_cell_in_pane(&mut h, "center.pane.secondary", "grid.cell.0.0.0")?;
    ensure(h.driver.state().views.center_stage.focused_split_pane == SplitPaneSlot::Secondary, "F28 setup: expected Secondary pane focused")?;

    // Open Find via Cmd+F and type a value present in Table B (`601`, from `base = 500 -> 500 + 100 + 1`).
    h.driver.press_egui_key(Key::F, Modifiers::COMMAND);
    ensure(h.driver.state().views.sheet_find.open, "F28: Cmd+F must open sheet_find bar")?;
    h.replace_textbox("sheet_find.query", "601")?;

    ensure(
        h.driver.state().views.center_stage.secondary_column_grid.active_find_matches.is_some(),
        "F28: Find in focused Secondary pane must highlight secondary_column_grid",
    )?;
    ensure(
        h.driver.state().views.column_grid.active_find_matches.is_none(),
        "F28: Find in focused Secondary pane must NOT highlight unfocused Primary column_grid",
    )?;

    // Closing Find via Escape must clear highlights in both panes.
    press_escape(&mut h)?;
    ensure(!h.driver.state().views.sheet_find.open, "F28: Escape must close sheet_find bar")?;
    ensure(
        h.driver.state().views.column_grid.active_find_matches.is_none()
            && h.driver.state().views.center_stage.secondary_column_grid.active_find_matches.is_none(),
        "F28: closing Find must clear active_find_matches in both Primary and Secondary panes",
    )
}

/// F30: In split view (`Table A | Table B`, with `Table C` also in the project), deleting the
/// focused Secondary sheet (`Table B`) and undoing MUST keep `focused_split_pane` synchronized with
/// `doc.active_sheet_id` so subsequent operations never target an unfocused Primary pane.
#[test]
fn vt_round3_f30_split_delete_and_undo_reconcile_focused_split_pane() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "F30 Table A", 0)?;
    let table_b = seed_column_table(&mut h, &clip, "F30 Table B", 500)?;
    let _table_c = seed_column_table(&mut h, &clip, "F30 Table C", 1000)?;

    h.select_sheet(&table_a)?;
    h.click("toolbar.split")?;
    h.click("toolbar.split.preset.two_up")?;
    click_cell_in_pane(&mut h, "center.pane.secondary", "grid.cell.0.0.0")?;
    ensure(
        h.driver.state().views.center_stage.focused_split_pane == SplitPaneSlot::Secondary,
        "F30 setup: Secondary pane must be focused before delete",
    )?;
    ensure(h.app().document().active_sheet_id.as_ref() == Some(&table_b), "F30 setup: Table B must be active")?;

    // Delete focused Secondary Table B via Edit > Delete Sheet and confirm cascade modal if opened.
    open_menu_click(&mut h, "menu.edit", &[], "menu.sheet.delete")?;
    if widget_info(&h, "nav.delete_confirm.confirm").is_some() {
        h.click("nav.delete_confirm.confirm")?;
    }
    ensure(h.app().document().data_sheet(&table_b).is_none(), "F30: Table B must be deleted")?;
    let sec_focused_after_del = h.driver.state().views.center_stage.focused_split_pane == SplitPaneSlot::Secondary;
    let focused_sheet_after_del = h.app().split.focused_pane_sheet(h.app().document(), sec_focused_after_del);
    ensure(
        focused_sheet_after_del == h.app().document().active_sheet_id,
        format!(
            "F30: after deleting focused Secondary sheet, focused_split_pane {:?} ({:?}) diverged from active_sheet_id {:?}",
            h.driver.state().views.center_stage.focused_split_pane,
            focused_sheet_after_del,
            h.app().document().active_sheet_id,
        ),
    )?;

    // Undo deletion via Cmd+Z: focused_split_pane MUST stay synced with doc.active_sheet_id.
    h.driver.press_egui_key(Key::Z, Modifiers::COMMAND);
    let sec_focused_after_undo = h.driver.state().views.center_stage.focused_split_pane == SplitPaneSlot::Secondary;
    let focused_sheet_after_undo = h.app().split.focused_pane_sheet(h.app().document(), sec_focused_after_undo);
    ensure(
        focused_sheet_after_undo == h.app().document().active_sheet_id,
        format!(
            "F30: after Cmd+Z undo, focused_split_pane {:?} ({:?}) diverged from active_sheet_id {:?}",
            h.driver.state().views.center_stage.focused_split_pane,
            focused_sheet_after_undo,
            h.app().document().active_sheet_id,
        ),
    )
}

/// F31: Opening the MV Formula Bar on Primary `MV_A` in split view (`MV_A | Table B`) and pressing
/// `F6` to switch focus to Secondary `Table B` MUST dismiss & surrender focus from `MV_A`'s formula
/// bar so subsequent typing + `Enter` NEVER mutates `MV_A`.
#[test]
fn vt_round3_f31_mv_formula_bar_surrenders_focus_on_f6_and_never_mutates_mv() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let mv_a = seed_mv_table(&mut h, &clip, "F31 MV A", 0)?;
    let _table_b = seed_column_table(&mut h, &clip, "F31 Table B", 500)?;

    h.select_sheet(&mv_a)?;
    h.click("toolbar.split")?;
    h.click("toolbar.split.preset.two_up")?;
    click_cell_in_pane(&mut h, "center.pane.primary", "grid.cell.0.1.0")?;

    // Open MV Formula Bar via Insert > Calculated Variable.
    open_menu_click(&mut h, "menu.insert", &[], "menu.ui.table.openFormulaBar")?;
    ensure(h.app().grid.formula_bar.active, "F31 setup: Insert > Calculated Variable must activate formula bar")?;
    let before_mv = table_snapshot(&h, &mv_a)?;

    // Press F6 to move focus from Primary MV_A to Secondary Table B.
    h.driver.press_egui_key(Key::F6, Modifiers::NONE);
    ensure(
        h.driver.state().views.center_stage.focused_split_pane == SplitPaneSlot::Secondary,
        "F31: F6 from Primary MV_A must focus Secondary Table B",
    )?;
    ensure(!h.app().grid.formula_bar.active, "F31: F6 leaving MV_A must cancel MV formula bar")?;

    // Typing and pressing Enter while Secondary Table B is focused MUST NOT mutate MV_A.
    h.driver.type_text("= [Var 2] + 1")?;
    h.driver.press_egui_key(Key::Enter, Modifiers::NONE);
    let after_mv = table_snapshot(&h, &mv_a)?;
    assert_exact_data_changes(&before_mv, &after_mv, &[], "F31: typing + Enter after F6 must NOT mutate MV_A")?;

    // Also verify non-F6 pointer click into Secondary Table B cancels MV_A's active formula bar.
    click_cell_in_pane(&mut h, "center.pane.primary", "grid.cell.0.1.0")?;
    open_menu_click(&mut h, "menu.insert", &[], "menu.ui.table.openFormulaBar")?;
    ensure(h.app().grid.formula_bar.active, "F31 part 2: formula bar must reopen on MV_A")?;
    click_cell_in_pane(&mut h, "center.pane.secondary", "grid.cell.0.0.0")?;
    ensure(
        h.driver.state().views.center_stage.focused_split_pane == SplitPaneSlot::Secondary,
        "F31 part 2: clicking Secondary Table B must focus Secondary",
    )?;
    ensure(!h.app().grid.formula_bar.active, "F31 part 2: pointer-clicking Secondary pane must cancel MV_A's formula bar")?;
    let after_mv2 = table_snapshot(&h, &mv_a)?;
    assert_exact_data_changes(&before_mv, &after_mv2, &[], "F31 part 2: MV_A must stay untouched after pointer switch")
}

/// Round-3/4 Navigator focus guard: when Navigator owns workspace focus (`ActiveWorkspacePane::Navigator`),
/// `Cmd+Shift+V` (`table.paste` ImportWizard) and `Cmd+X` (`edit.cut`) MUST be blocked so the
/// unfocused table neither opens the import wizard nor cuts selected cells / clobbers the clipboard.
#[test]
fn vt_round3_navigator_focus_blocks_paste_transpose_shortcut() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "F34 Nav Guard A", 0)?;
    h.driver.advance_time(0.6);
    h.click("grid.cell.0.0.0")?;
    let nav_wid = format!("nav.sheet.{}", table_a.as_str());
    h.click(&nav_wid)?;
    ensure(
        h.app().nav.active_pane == curvebook_ui_egui::workspace_nav::ActiveWorkspacePane::Navigator,
        "Navigator click should focus Navigator pane",
    )?;

    clip.seed_text("991\t992\n993\t994");
    let before = ProjectTablesSnapshot::capture(&h);
    h.driver.press_egui_key(Key::V, Modifiers::COMMAND | Modifiers::SHIFT);
    ensure(!h.app().grid.import.open, "Cmd+Shift+V while Navigator holds focus must NOT open ImportWizard")?;
    ensure(
        matches!(h.app().canvas_dialogs.active_dialog, ActiveDialog::None),
        "Cmd+Shift+V while Navigator holds focus must NOT open any modal dialog",
    )?;
    assert_all_tables_unchanged(&before, &ProjectTablesSnapshot::capture(&h), true, "Cmd+Shift+V while Navigator holds focus")?;

    // Cmd+X while Navigator holds focus must NOT cut selected cell (0,0,0) or overwrite clipboard.
    h.driver.press_egui_key(Key::X, Modifiers::COMMAND);
    ensure(
        clip.last_text().as_deref() == Some("991\t992\n993\t994"),
        "Cmd+X while Navigator holds focus must NOT overwrite clipboard with table cells",
    )?;
    assert_all_tables_unchanged(&before, &ProjectTablesSnapshot::capture(&h), true, "Cmd+X while Navigator holds focus")
}
