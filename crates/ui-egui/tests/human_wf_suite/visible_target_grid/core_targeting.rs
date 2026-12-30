//! Core single-view & multi-sheet `visible-target` guards (kept API-compatible with `2b4a344b1`,
//! `8d4a55a43`, and `HEAD` for Step 3 historical bug proofs and Step 4 live discovery).

use curvebook_ui_egui::interaction::KeyModifiers;

use crate::human_wf_common::{TestRes, ensure};

use super::{
    CellSnap, ProjectTablesSnapshot, assert_all_tables_unchanged, assert_exact_data_changes, assert_exact_x_changes,
    assert_only_subset_data_cells_changed, assert_other_tables_unchanged, assert_table_unchanged, block_2x2, click_cell, click_cell_mods,
    click_if_enabled, click_toolbar_dropdown, click_x_cell, create_info_sheet, create_layout_sheet, dismiss_any_modal, drag_between,
    first_graph_sheet, menu_item_enabled, new_harness_with_clipboard, open_menu_click, press_escape, press_key_mods, right_click, seed_column_table,
    seed_grouped_table, seed_mv_table, seed_xy_table, snap_table, toolbar_dropdown_item_enabled, try_menu_click, try_palette_command, widget_enabled,
};

#[derive(Clone, Copy)]
enum PasteEntry {
    Shortcut,
    Toolbar,
    Menu,
    ContextMenuAtTopLeft,
}

impl PasteEntry {
    const fn label(self) -> &'static str {
        match self {
            Self::Shortcut => "Cmd+V",
            Self::Toolbar => "toolbar.paste",
            Self::Menu => "Edit>Paste",
            Self::ContextMenuAtTopLeft => "grid.ctx.paste(top-left)",
        }
    }

    fn invoke(self, h: &mut crate::human_wf_common::EguiWfHarness, top_left_wid: &str) -> TestRes {
        match self {
            Self::Shortcut => press_key_mods(h, "V", true, false),
            Self::Toolbar => h.click("toolbar.paste"),
            Self::Menu => open_menu_click(h, "menu.edit", &[], "menu.edit.paste"),
            Self::ContextMenuAtTopLeft => {
                right_click(h, top_left_wid)?;
                h.click("grid.ctx.paste")
            }
        }
    }
}

/// 1. Forward & reverse rectangular selections (Shift+Arrow AND pointer drag in every direction:
///    TL->BR, BR->TL, R->L, B->T, BL->TR, TR->BL) across Column, XY, Grouped (multi-subcol), and
///    Multiple Variables must anchor Paste at the visible TOP-LEFT of the selection — never at the
///    trailing cursor end (`CB-1819`).
#[test]
fn vt_grid_reverse_and_forward_paste_anchors_at_top_left_across_archetypes() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();

    // --- Column table: all 6 directions via Shift+Arrow and pointer drag, across all 4 Paste entries ---
    let col_id = seed_column_table(&mut h, &clip, "VT Col Paste", 0)?;
    let entries = [PasteEntry::Shortcut, PasteEntry::Toolbar, PasteEntry::Menu, PasteEntry::ContextMenuAtTopLeft];

    // Forward TL(0,0)->BR(1,1) via Shift+Right + Shift+Down (classic CB-1819 trigger where active=(1,1)).
    for (idx, entry) in entries.iter().enumerate() {
        let base = 500.0 + (idx as f64) * 10.0;
        let vals = [[base + 1.0, base + 2.0], [base + 3.0, base + 4.0]];
        clip.seed_text(format!("{}\t{}\n{}\t{}", vals[0][0], vals[0][1], vals[1][0], vals[1][1]));
        let before = snap_table(&h, &col_id)?;
        click_cell(&mut h, 0, 0, 0)?;
        press_key_mods(&mut h, "ArrowRight", false, true)?;
        press_key_mods(&mut h, "ArrowDown", false, true)?;
        entry.invoke(&mut h, "grid.cell.0.0.0")?;
        let after = snap_table(&h, &col_id)?;
        assert_exact_data_changes(&before, &after, &block_2x2(0, 0, vals), &format!("Column forward Shift+Arrow via {}", entry.label()))?;
    }

    struct RevPasteCase {
        label: &'static str,
        from_wid: &'static str,
        to_wid: &'static str,
        top_left: (usize, usize),
        entry: PasteEntry,
        use_drag: bool,
    }
    let rev_cases = [
        RevPasteCase {
            label: "BR->TL drag",
            from_wid: "grid.cell.2.2.0",
            to_wid: "grid.cell.1.1.0",
            top_left: (1, 1),
            entry: PasteEntry::Shortcut,
            use_drag: true,
        },
        RevPasteCase {
            label: "BR->TL Shift+Arrow",
            from_wid: "grid.cell.2.2.0",
            to_wid: "grid.cell.1.1.0",
            top_left: (1, 1),
            entry: PasteEntry::Toolbar,
            use_drag: false,
        },
        RevPasteCase {
            label: "TR->BL drag",
            from_wid: "grid.cell.0.2.0",
            to_wid: "grid.cell.1.1.0",
            top_left: (0, 1),
            entry: PasteEntry::Shortcut,
            use_drag: true,
        },
        RevPasteCase {
            label: "BL->TR drag",
            from_wid: "grid.cell.2.0.0",
            to_wid: "grid.cell.1.1.0",
            top_left: (1, 0),
            entry: PasteEntry::Menu,
            use_drag: true,
        },
        RevPasteCase {
            label: "R->L single-row drag",
            from_wid: "grid.cell.3.2.0",
            to_wid: "grid.cell.3.1.0",
            top_left: (3, 1),
            entry: PasteEntry::Toolbar,
            use_drag: true,
        },
        RevPasteCase {
            label: "B->T single-col drag",
            from_wid: "grid.cell.2.0.0",
            to_wid: "grid.cell.1.0.0",
            top_left: (1, 0),
            entry: PasteEntry::Menu,
            use_drag: true,
        },
    ];
    for (idx, case) in rev_cases.iter().enumerate() {
        let RevPasteCase { label, from_wid, to_wid, top_left: (r0, c0), entry, use_drag } = *case;
        let base = 600.0 + (idx as f64) * 10.0;
        let before = snap_table(&h, &col_id)?;
        if use_drag {
            drag_between(&mut h, from_wid, to_wid)?;
        } else {
            click_cell(&mut h, 2, 2, 0)?;
            press_key_mods(&mut h, "ArrowLeft", false, true)?;
            press_key_mods(&mut h, "ArrowUp", false, true)?;
        }
        if label.contains("single-row") {
            clip.seed_text(format!("{}\t{}", base + 1.0, base + 2.0));
            entry.invoke(&mut h, &format!("grid.cell.{r0}.{c0}.0"))?;
            let after = snap_table(&h, &col_id)?;
            let expected = vec![((r0, c0, 0), CellSnap::num(base + 1.0)), ((r0, c0 + 1, 0), CellSnap::num(base + 2.0))];
            assert_exact_data_changes(&before, &after, &expected, &format!("Column {label} via {}", entry.label()))?;
        } else if label.contains("single-col") {
            clip.seed_text(format!("{}\n{}", base + 1.0, base + 2.0));
            entry.invoke(&mut h, &format!("grid.cell.{r0}.{c0}.0"))?;
            let after = snap_table(&h, &col_id)?;
            let expected = vec![((r0, c0, 0), CellSnap::num(base + 1.0)), ((r0 + 1, c0, 0), CellSnap::num(base + 2.0))];
            assert_exact_data_changes(&before, &after, &expected, &format!("Column {label} via {}", entry.label()))?;
        } else {
            let vals = [[base + 1.0, base + 2.0], [base + 3.0, base + 4.0]];
            clip.seed_text(format!("{}\t{}\n{}\t{}", vals[0][0], vals[0][1], vals[1][0], vals[1][1]));
            entry.invoke(&mut h, &format!("grid.cell.{r0}.{c0}.0"))?;
            let after = snap_table(&h, &col_id)?;
            assert_exact_data_changes(
                &before,
                &after,
                &block_2x2(r0, c0, vals),
                &format!(
                    "Column {label} via {} (active={:?}, sel_sheet={:?}, inline_edit={}, err={:?})",
                    entry.label(),
                    h.app().grid.active_cell_for_sheet(&col_id),
                    h.app().grid.selection_sheet_id(),
                    h.driver.state().views.column_grid.inline_edit.is_some(),
                    h.driver.state().last_intent_error
                ),
            )?;
        }
    }

    // --- XY table: forward & reverse drag in Y columns leaves X column & outside Y cells untouched ---
    let xy_id = seed_xy_table(&mut h, &clip, "VT XY Paste", 1000)?;
    for &(label, from_wid, to_wid, base, entry) in &[
        ("XY forward TL->BR", "grid.cell.0.0.0", "grid.cell.1.1.0", 710.0, PasteEntry::Shortcut),
        ("XY reverse BR->TL", "grid.cell.2.1.0", "grid.cell.1.0.0", 730.0, PasteEntry::Toolbar),
    ] {
        let vals = [[base + 1.0, base + 2.0], [base + 3.0, base + 4.0]];
        clip.seed_text(format!("{}\t{}\n{}\t{}", vals[0][0], vals[0][1], vals[1][0], vals[1][1]));
        let before = snap_table(&h, &xy_id)?;
        drag_between(&mut h, from_wid, to_wid)?;
        let (r0, c0) = if label.contains("forward") { (0, 0) } else { (1, 0) };
        entry.invoke(&mut h, &format!("grid.cell.{r0}.{c0}.0"))?;
        let after = snap_table(&h, &xy_id)?;
        assert_exact_data_changes(&before, &after, &block_2x2(r0, c0, vals), label)?;
    }

    // --- Grouped table (multi-subcol): reverse drag spanning subcols (1,1,0) -> (0,0,1) anchors at (0,0,1) ---
    let grp_id = seed_grouped_table(&mut h, &clip, "VT Grouped Paste", 2000)?;
    {
        let before = snap_table(&h, &grp_id)?;
        let sc0 = before.subcols[0];
        // Drag reverse from (row 1, col 1, subcol 0) to (row 0, col 0, subcol sc0-1): spans 2 rows x 2 flat cols.
        let top_left_sc = sc0 - 1;
        drag_between(&mut h, "grid.cell.1.1.0", &format!("grid.cell.0.0.{top_left_sc}"))?;
        clip.seed_text("811\t812\n821\t822");
        press_key_mods(&mut h, "V", true, false)?;
        let after = snap_table(&h, &grp_id)?;
        let expected = vec![
            ((0, 0, top_left_sc), CellSnap::num(811.0)),
            ((0, 1, 0), CellSnap::num(812.0)),
            ((1, 0, top_left_sc), CellSnap::num(821.0)),
            ((1, 1, 0), CellSnap::num(822.0)),
        ];
        assert_exact_data_changes(&before, &after, &expected, "Grouped reverse cross-column subcol paste")?;
    }

    // --- Multiple Variables table: forward & reverse paste on continuous columns leaves categorical col 0 untouched ---
    let mv_id = seed_mv_table(&mut h, &clip, "VT MV Paste", 3000)?;
    {
        let before = snap_table(&h, &mv_id)?;
        drag_between(&mut h, "grid.cell.2.2.0", "grid.cell.1.1.0")?;
        clip.seed_text("911\t912\n921\t922");
        open_menu_click(&mut h, "menu.edit", &[], "menu.edit.paste")?;
        let after = snap_table(&h, &mv_id)?;
        assert_exact_data_changes(&before, &after, &block_2x2(1, 1, [[911.0, 912.0], [921.0, 922.0]]), "MV reverse BR->TL Edit>Paste")?;
    }

    Ok(())
}

/// 1b. Right-clicking an interior/bottom-right cell of a visibly highlighted selection and clicking
///     `grid.ctx.paste` MUST anchor at the top-left of the visible selection (or move the visible
///     selection first), NEVER silently writing outside the visibly highlighted range.
#[test]
fn vt_grid_context_menu_paste_inside_selection_anchors_at_visible_top_left() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let col_id = seed_column_table(&mut h, &clip, "VT Ctx Paste Anchor", 0)?;
    let before = snap_table(&h, &col_id)?;

    // Highlight (0,0)..=(1,1) visibly, then right-click (1,1) inside the highlighted block and click Paste Here.
    drag_between(&mut h, "grid.cell.0.0.0", "grid.cell.1.1.0")?;
    clip.seed_text("701\t702\n711\t712");
    right_click(&mut h, "grid.cell.1.1.0")?;
    h.click("grid.ctx.paste")?;

    let after = snap_table(&h, &col_id)?;
    assert_exact_data_changes(
        &before,
        &after,
        &block_2x2(0, 0, [[701.0, 702.0], [711.0, 712.0]]),
        "grid.ctx.paste right-clicked at bottom-right (1,1) of highlighted (0,0)..=(1,1)",
    )
}

/// 2. Discontiguous (`Ctrl+Click`), whole-row, whole-column, whole-table (`Cmd+A`), and reverse
///    selections across Cut, Copy, Clear, and Exclude/Include via keyboard, toolbar, menu, and
///    context menu MUST mutate ONLY the exact visibly selected cells (`CB-1876`).
#[test]
fn vt_grid_discontiguous_and_bulk_selection_cut_copy_clear_exclude() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let col_id = seed_column_table(&mut h, &clip, "VT Discontig & Bulk", 0)?;
    let ctrl = KeyModifiers { ctrl: true, ..Default::default() };

    // --- Discontiguous Ctrl+Click (0,0) + (2,0) with unselected gap at (1,0) ---
    let select_discontig = |h: &mut crate::human_wf_common::EguiWfHarness| -> TestRes {
        click_cell(h, 0, 0, 0)?;
        click_cell_mods(h, 2, 0, 0, ctrl)
    };

    // Exclude via Menu (`Edit > Exclusions > Exclude Cells`) -> CB-1876 regression guard!
    {
        let before = snap_table(&h, &col_id)?;
        select_discontig(&mut h)?;
        open_menu_click(&mut h, "menu.edit", &["menu.edit.exclusions"], "menu.table.excludeCells")?;
        let after = snap_table(&h, &col_id)?;
        let expected = vec![
            ((0, 0, 0), before.data_at(0, 0, 0)?.clone().with_excluded(true)),
            ((2, 0, 0), before.data_at(2, 0, 0)?.clone().with_excluded(true)),
        ];
        assert_exact_data_changes(&before, &after, &expected, "Discontiguous Edit>Exclusions>Exclude Cells (gap (1,0) untouched)")?;
    }

    // Re-include via Toolbar (`toolbar.exclude` -> `toolbar.exclude.cells`).
    {
        let before = snap_table(&h, &col_id)?;
        select_discontig(&mut h)?;
        click_toolbar_dropdown(&mut h, "toolbar.exclude", "toolbar.exclude.cells")?;
        let after = snap_table(&h, &col_id)?;
        let expected = vec![
            ((0, 0, 0), before.data_at(0, 0, 0)?.clone().with_excluded(false)),
            ((2, 0, 0), before.data_at(2, 0, 0)?.clone().with_excluded(false)),
        ];
        assert_exact_data_changes(&before, &after, &expected, "Discontiguous toolbar.exclude.cells toggle back")?;
    }

    // Exclude via Cmd+E, then re-include via grid.ctx.exclude.
    {
        let before = snap_table(&h, &col_id)?;
        select_discontig(&mut h)?;
        press_key_mods(&mut h, "E", true, false)?;
        let after = snap_table(&h, &col_id)?;
        let expected = vec![
            ((0, 0, 0), before.data_at(0, 0, 0)?.clone().with_excluded(true)),
            ((2, 0, 0), before.data_at(2, 0, 0)?.clone().with_excluded(true)),
        ];
        assert_exact_data_changes(&before, &after, &expected, "Discontiguous Cmd+E exclude")?;

        right_click(&mut h, "grid.cell.2.0.0")?;
        h.click("grid.ctx.exclude")?;
        let after_inc = snap_table(&h, &col_id)?;
        assert_table_unchanged(&before, &after_inc, "Discontiguous grid.ctx.exclude toggle back")?;
    }

    // Copy discontiguous (0,0) + (2,0) via Cmd+C: clipboard must NOT include gap cell (1,0) = 201!
    {
        let before = snap_table(&h, &col_id)?;
        select_discontig(&mut h)?;
        press_key_mods(&mut h, "C", true, false)?;
        let copied = clip.last_text().unwrap_or_default();
        ensure(
            copied.contains("101") && copied.contains("301") && !copied.contains("201"),
            format!("Discontiguous Cmd+C clipboard must contain 101 & 301 without unselected gap 201, got {copied:?}"),
        )?;
        assert_table_unchanged(&before, &snap_table(&h, &col_id)?, "Discontiguous Cmd+C must not mutate table")?;
    }

    // Cut discontiguous (0,0) + (2,0) via Cmd+X: ONLY (0,0) and (2,0) cleared, gap (1,0) untouched!
    {
        let before = snap_table(&h, &col_id)?;
        select_discontig(&mut h)?;
        press_key_mods(&mut h, "X", true, false)?;
        let after = snap_table(&h, &col_id)?;
        let expected = vec![((0, 0, 0), CellSnap::empty()), ((2, 0, 0), CellSnap::empty())];
        assert_exact_data_changes(&before, &after, &expected, "Discontiguous Cmd+X cut")?;
        let cut_txt = clip.last_text().unwrap_or_default();
        ensure(
            cut_txt.contains("101") && cut_txt.contains("301") && !cut_txt.contains("201"),
            format!("Discontiguous Cmd+X clipboard must exclude gap 201, got {cut_txt:?}"),
        )?;
    }

    // Clear discontiguous (0,1) + (2,1) via toolbar.table_clear, then (0,2) + (3,2) via Delete & Backspace.
    {
        let before = snap_table(&h, &col_id)?;
        click_cell(&mut h, 0, 1, 0)?;
        click_cell_mods(&mut h, 2, 1, 0, ctrl)?;
        h.click("toolbar.table_clear")?;
        let after = snap_table(&h, &col_id)?;
        assert_exact_data_changes(
            &before,
            &after,
            &[((0, 1, 0), CellSnap::empty()), ((2, 1, 0), CellSnap::empty())],
            "Discontiguous toolbar.table_clear",
        )?;

        let before_del = snap_table(&h, &col_id)?;
        click_cell(&mut h, 0, 2, 0)?;
        click_cell_mods(&mut h, 3, 2, 0, ctrl)?;
        press_key_mods(&mut h, "Delete", false, false)?;
        let after_del = snap_table(&h, &col_id)?;
        assert_exact_data_changes(
            &before_del,
            &after_del,
            &[((0, 2, 0), CellSnap::empty()), ((3, 2, 0), CellSnap::empty())],
            "Discontiguous Delete key clear",
        )?;
    }

    // --- Whole-row (`grid.row_num.1`), whole-column (`grid.col_title.1`), whole-table (`Cmd+A`) ---
    let bulk_id = seed_column_table(&mut h, &clip, "VT Bulk Ops", 1000)?;
    {
        // Whole row 1 -> Backspace clears ONLY row 1 across all columns.
        let before = snap_table(&h, &bulk_id)?;
        h.click("grid.row_num.1")?;
        press_key_mods(&mut h, "Backspace", false, false)?;
        let after = snap_table(&h, &bulk_id)?;
        let expected: Vec<_> = (0..before.cols).map(|c| ((1, c, 0), CellSnap::empty())).collect();
        assert_exact_data_changes(&before, &after, &expected, "Whole-row Backspace clear")?;

        // Whole subcolumn on Grouped table (`grid.subcol_hdr.1.0`) -> toolbar.table_clear.options -> exclude ONLY col 1 subcol 0!
        let grp_bulk = seed_grouped_table(&mut h, &clip, "VT Bulk Grouped Col", 2000)?;
        let before_col = snap_table(&h, &grp_bulk)?;
        h.driver.advance_time(0.6);
        h.click("grid.subcol_hdr.1.0")?;
        click_toolbar_dropdown(&mut h, "toolbar.table_clear.options", "toolbar.table_clear.exclude")?;
        let after_col = snap_table(&h, &grp_bulk)?;
        let expected_col: Vec<_> = (0..before_col.rows)
            .filter_map(|r| {
                let cell = before_col.data_at(r, 1, 0).ok()?;
                (!cell.value.is_empty()).then(|| ((r, 1, 0), cell.clone().with_excluded(true)))
            })
            .collect();
        assert_only_subset_data_cells_changed(
            &before_col,
            &after_col,
            &(0..before_col.rows).map(|r| (r, 1, 0)).collect::<Vec<_>>(),
            "Whole-subcol exclude must leave col 0 and col 1 subcol 1 untouched",
        )?;
        for ((r, c, sc), want) in &expected_col {
            let actual = after_col.data_at(*r, *c, *sc)?;
            ensure(actual.approx_eq(want), format!("Whole-subcol exclude cell ({r},{c},{sc}): expected={want}, actual={actual}"))?;
        }
        h.select_sheet(&bulk_id)?;

        // Whole table (`Cmd+A`) -> toolbar.cut clears every populated cell and puts all rows on clipboard.
        let before_all = snap_table(&h, &bulk_id)?;
        click_cell(&mut h, 0, 0, 0)?;
        press_key_mods(&mut h, "A", true, false)?;
        h.click("toolbar.cut")?;
        let after_all = snap_table(&h, &bulk_id)?;
        let mut expected_all = Vec::new();
        for r in 0..before_all.rows {
            for c in 0..before_all.cols {
                expected_all.push(((r, c, 0), CellSnap::empty()));
            }
        }
        assert_exact_data_changes(&before_all, &after_all, &expected_all, "Whole-table Cmd+A + toolbar.cut")?;
    }

    Ok(())
}

/// 2b. Pasting a multi-row payload onto a discontiguous selection (`(0,0)` + `(2,0)`, where `(1,0)`
///     is visibly UNSELECTED) MUST NEVER silently overwrite the unselected gap cell `(1,0)`.
#[test]
fn vt_grid_discontiguous_paste_does_not_overwrite_unselected_gap() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let col_id = seed_column_table(&mut h, &clip, "VT Discontig Paste", 0)?;
    let ctrl = KeyModifiers { ctrl: true, ..Default::default() };

    for entry in [PasteEntry::Shortcut, PasteEntry::Toolbar, PasteEntry::Menu, PasteEntry::ContextMenuAtTopLeft] {
        let before = snap_table(&h, &col_id)?;
        click_cell(&mut h, 0, 0, 0)?;
        click_cell_mods(&mut h, 2, 0, 0, ctrl)?;
        clip.seed_text("888\n999");
        entry.invoke(&mut h, "grid.cell.0.0.0")?;
        let after = snap_table(&h, &col_id)?;
        assert_only_subset_data_cells_changed(
            &before,
            &after,
            &[(0, 0, 0), (2, 0, 0)],
            &format!("Discontiguous paste (selected=(0,0)+(2,0), unselected gap=(1,0)) via {}", entry.label()),
        )?;
    }

    Ok(())
}

/// 3. XY multi-row X-column selection (forward & reverse via Shift+Arrow AND pointer drag):
///    Paste must anchor at top-left X row, and Exclude / Clear / Cut must act on ALL visibly
///    selected X cells consistently across keyboard, toolbar, menu, and context menu.
#[test]
fn vt_grid_xy_multi_row_x_selection_paste_exclude_clear_cut() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let xy_id = seed_xy_table(&mut h, &clip, "VT XY Multi-X", 0)?;

    // Forward Shift+Arrow X rows 0..=2 -> toolbar.exclude -> toolbar.exclude.cells must exclude X[0..=2], not just trailing X[2].
    {
        let before = snap_table(&h, &xy_id)?;
        click_x_cell(&mut h, 0, 0)?;
        press_key_mods(&mut h, "ArrowDown", false, true)?;
        press_key_mods(&mut h, "ArrowDown", false, true)?;
        click_toolbar_dropdown(&mut h, "toolbar.exclude", "toolbar.exclude.cells")?;
        let after = snap_table(&h, &xy_id)?;
        let expected = vec![
            ((0, 0), before.x_at(0, 0)?.clone().with_excluded(true)),
            ((1, 0), before.x_at(1, 0)?.clone().with_excluded(true)),
            ((2, 0), before.x_at(2, 0)?.clone().with_excluded(true)),
        ];
        assert_exact_x_changes(&before, &after, &expected, "XY forward Shift+Arrow X[0..=2] via toolbar.exclude.cells")?;
    }

    // Reverse drag X[2]->X[0] -> Edit>Exclusions>Exclude Cells must re-include ALL 3 selected X cells.
    {
        let before = snap_table(&h, &xy_id)?;
        drag_between(&mut h, "grid.xcell.2.0", "grid.xcell.0.0")?;
        open_menu_click(&mut h, "menu.edit", &["menu.edit.exclusions"], "menu.table.excludeCells")?;
        let after = snap_table(&h, &xy_id)?;
        let expected = vec![
            ((0, 0), before.x_at(0, 0)?.clone().with_excluded(false)),
            ((1, 0), before.x_at(1, 0)?.clone().with_excluded(false)),
            ((2, 0), before.x_at(2, 0)?.clone().with_excluded(false)),
        ];
        assert_exact_x_changes(&before, &after, &expected, "XY reverse drag X[2..=0] via Edit>Exclusions>Exclude Cells")?;
    }

    // Forward drag X[0]->X[1] -> toolbar.paste with "77\n88" must anchor at TOP X[0] (writing X[0]=77, X[1]=88), NEVER at trailing X[1]!
    {
        let before = snap_table(&h, &xy_id)?;
        drag_between(&mut h, "grid.xcell.0.0", "grid.xcell.1.0")?;
        clip.seed_text("77\n88");
        h.click("toolbar.paste")?;
        let after = snap_table(&h, &xy_id)?;
        let expected = vec![((0, 0), CellSnap::num(77.0)), ((1, 0), CellSnap::num(88.0))];
        assert_exact_x_changes(&before, &after, &expected, "XY forward drag X[0..=1] toolbar.paste must anchor at X[0]")?;
    }

    // Reverse Shift+Arrow X[2]->X[1] -> toolbar.table_clear must clear BOTH X[1] and X[2] (leaving X[0], X[3], and Y untouched).
    {
        let before = snap_table(&h, &xy_id)?;
        click_x_cell(&mut h, 2, 0)?;
        press_key_mods(&mut h, "ArrowUp", false, true)?;
        h.click("toolbar.table_clear")?;
        let after = snap_table(&h, &xy_id)?;
        let expected = vec![((1, 0), CellSnap::empty()), ((2, 0), CellSnap::empty())];
        assert_exact_x_changes(&before, &after, &expected, "XY reverse Shift+Arrow X[2..=1] via toolbar.table_clear")?;
    }

    Ok(())
}

/// 4. Hidden-table isolation on non-table views (Results, Graph, Info, Page Layout):
///    With Table A populated & selected and Table B populated, switching to Results, Graph, Info,
///    or Page Layout and firing shortcuts, toolbar buttons, top menu bar items, and Command Palette
///    table commands MUST leave Table A and Table B 100% untouched with zero spurious undo entries
///    (catches `CB-1963` on `2b4a344b1` and `CB-2117` on `8d4a55a43`).
#[test]
fn vt_grid_hidden_table_isolation_non_table_views() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "Hidden Table A", 0)?;
    let _table_b = seed_column_table(&mut h, &clip, "Hidden Table B", 500)?;

    // Leave Table A selected with a real multi-cell selection so stale hidden selection exists.
    h.select_sheet(&table_a)?;
    drag_between(&mut h, "grid.cell.0.0.0", "grid.cell.1.1.0")?;

    // Create Results, Info, Page Layout sheets and find auto-created Graph sheet.
    let results_id = h.run_analyze_entry("descriptive", "analyze.entry.stats.descriptive")?;
    let graph_id = first_graph_sheet(h.app().document())?;
    let info_id = create_info_sheet(&mut h)?;
    let layout_id = create_layout_sheet(&mut h)?;

    let views = [("ResultSheet", results_id, true), ("InfoSheet", info_id, true), ("GraphSheet", graph_id, false), ("LayoutSheet", layout_id, false)];

    for (view_name, sheet_id, paste_must_be_disabled) in views {
        h.select_sheet(&sheet_id)?;
        clip.seed_text("999\t998\n997\t996");
        let before = ProjectTablesSnapshot::capture(&h);

        // CB-1963 check: toolbar.paste must be disabled on Results and Info sheets.
        if paste_must_be_disabled {
            let paste_en = widget_enabled(&h, "toolbar.paste")?;
            ensure(!paste_en, format!("{view_name}: toolbar.paste must be disabled on non-editable sheet (CB-1963)"))?;
        }
        // toolbar.table_clear must be disabled on every non-table sheet.
        ensure(!widget_enabled(&h, "toolbar.table_clear")?, format!("{view_name}: toolbar.table_clear must be disabled"))?;

        // CB-2117 check: Edit > Exclusions > Exclude Cells & Exclude with Reason must be disabled on non-table sheets.
        ensure(
            !menu_item_enabled(&mut h, "menu.edit", &["menu.edit.exclusions"], "menu.table.excludeCells")?,
            format!("{view_name}: Edit>Exclusions>Exclude Cells must be disabled (CB-2117)"),
        )?;
        ensure(
            !menu_item_enabled(&mut h, "menu.edit", &["menu.edit.exclusions"], "menu.ui.grid.excludeWithReason")?,
            format!("{view_name}: Edit>Exclusions>Exclude with Reason must be disabled (CB-2117)"),
        )?;

        // Fire all keyboard shortcuts while viewing the non-table sheet.
        for &(key, cmd) in &[("V", true), ("X", true), ("E", true), ("Delete", false), ("Backspace", false)] {
            press_key_mods(&mut h, key, cmd, false)?;
            let after = ProjectTablesSnapshot::capture(&h);
            assert_all_tables_unchanged(&before, &after, true, &format!("{view_name}: shortcut {key} (cmd={cmd})"))?;
        }

        // Click toolbar.paste (if enabled on Graph/Layout) — must NEVER mutate any data table!
        if !paste_must_be_disabled {
            let _ = click_if_enabled(&mut h, "toolbar.paste")?;
            dismiss_any_modal(&mut h)?;
            assert_all_tables_unchanged(&before, &ProjectTablesSnapshot::capture(&h), false, &format!("{view_name}: toolbar.paste"))?;
        }

        // Try menu Edit > Paste and Edit > Cut if enabled — must NEVER mutate any data table!
        if try_menu_click(&mut h, "menu.edit", &[], "menu.edit.paste")? {
            dismiss_any_modal(&mut h)?;
            assert_all_tables_unchanged(&before, &ProjectTablesSnapshot::capture(&h), false, &format!("{view_name}: Edit>Paste"))?;
        }
        if try_menu_click(&mut h, "menu.edit", &[], "menu.edit.cut")? {
            dismiss_any_modal(&mut h)?;
            assert_all_tables_unchanged(&before, &ProjectTablesSnapshot::capture(&h), false, &format!("{view_name}: Edit>Cut"))?;
        }

        // Command Palette: table.excludeCells & table.clearCells must NOT be executable on hidden tables (CB-2117)!
        for &(query, cmd_id) in &[("exclude cells", "table.excludeCells"), ("clear cells", "table.clearCells")] {
            let ran = try_palette_command(&mut h, query, cmd_id)?;
            dismiss_any_modal(&mut h)?;
            let after = ProjectTablesSnapshot::capture(&h);
            assert_all_tables_unchanged(&before, &after, true, &format!("{view_name}: Command Palette `{cmd_id}` (enabled={ran:?})"))?;
            ensure(ran != Some(true), format!("{view_name}: Command Palette `{cmd_id}` must not be enabled on a non-table view (CB-2117)"))?;
        }
    }

    Ok(())
}

/// 4b. Toolbar `Paste Special` table-only items (`table.paste`, `table.pasteTranspose`, `table.pasteLink`)
///     and `toolbar.cut` must NOT stay enabled to target hidden Table A on Results/Info/Graph/Layout sheets.
#[test]
fn vt_grid_toolbar_paste_special_and_cut_isolated_on_non_table_sheets() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "Hidden Table A", 0)?;
    drag_between(&mut h, "grid.cell.0.0.0", "grid.cell.1.1.0")?;

    let results_id = h.run_analyze_entry("descriptive", "analyze.entry.stats.descriptive")?;
    let graph_id = first_graph_sheet(h.app().document())?;
    let info_id = create_info_sheet(&mut h)?;
    let layout_id = create_layout_sheet(&mut h)?;

    for (view_name, sheet_id) in [("ResultSheet", results_id), ("InfoSheet", info_id), ("GraphSheet", graph_id), ("LayoutSheet", layout_id)] {
        h.select_sheet(&sheet_id)?;
        clip.seed_text("999\t998\n997\t996");
        let before = ProjectTablesSnapshot::capture(&h);

        // Table-only Paste Special items must be disabled (or dropdown disabled) on every non-table view.
        for item_wid in ["toolbar.paste_special.paste", "toolbar.paste_special.transpose", "toolbar.paste_special.link"] {
            let item_en = toolbar_dropdown_item_enabled(&mut h, "toolbar.paste_special", item_wid)?;
            ensure(
                item_en != Some(true),
                format!("{view_name}: `{item_wid}` must NOT be enabled on a non-table view (would target hidden Table `{}`)", table_a.as_str()),
            )?;
        }

        // On ResultSheet & InfoSheet, toolbar.paste_special.default and toolbar.cut have no editable paste/cut target.
        if matches!(view_name, "ResultSheet" | "InfoSheet") {
            let default_en = toolbar_dropdown_item_enabled(&mut h, "toolbar.paste_special", "toolbar.paste_special.default")?;
            ensure(
                default_en != Some(true),
                format!("{view_name}: `toolbar.paste_special.default` must NOT be enabled on read-only/non-table sheet"),
            )?;
            let cut_en = widget_enabled(&h, "toolbar.cut")?;
            ensure(!cut_en, format!("{view_name}: `toolbar.cut` must NOT be enabled on non-table sheet"))?;
        }

        assert_all_tables_unchanged(&before, &ProjectTablesSnapshot::capture(&h), true, &format!("{view_name}: toolbar paste_special/cut audit"))?;
    }

    Ok(())
}

/// 5a. Hidden-table isolation while Welcome Hub (`toolbar.home`) covers the active DataSheet:
///     table-mutating shortcuts, toolbar buttons, and menus MUST be disabled or no-op and leave
///     hidden Table A 100% untouched with zero spurious undo entries.
#[test]
fn vt_grid_hidden_table_isolation_welcome_hub() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "Covered Table A", 0)?;
    drag_between(&mut h, "grid.cell.0.0.0", "grid.cell.1.1.0")?;

    h.click("toolbar.home")?;
    ensure(h.driver.state().views.launcher_open, "toolbar.home did not open Welcome Hub")?;
    clip.seed_text("999\t998\n997\t996");
    let before_welcome = ProjectTablesSnapshot::capture(&h);

    for &(key, cmd) in &[("V", true), ("X", true), ("E", true), ("Delete", false), ("Backspace", false)] {
        press_key_mods(&mut h, key, cmd, false)?;
        assert_all_tables_unchanged(
            &before_welcome,
            &ProjectTablesSnapshot::capture(&h),
            true,
            &format!("Welcome Hub covering `{}`: shortcut {key} (cmd={cmd})", table_a.as_str()),
        )?;
    }

    for wid in ["toolbar.paste", "toolbar.cut", "toolbar.table_clear", "toolbar.exclude"] {
        ensure(!widget_enabled(&h, wid)?, format!("Welcome Hub covering `{}`: toolbar `{wid}` must be disabled", table_a.as_str()))?;
    }
    for (sub, item) in [(&[][..], "menu.edit.paste"), (&[][..], "menu.edit.cut"), (&["menu.edit.exclusions"][..], "menu.table.excludeCells")] {
        ensure(
            !menu_item_enabled(&mut h, "menu.edit", sub, item)?,
            format!("Welcome Hub covering `{}`: menu `{item}` must be disabled", table_a.as_str()),
        )?;
    }
    assert_all_tables_unchanged(
        &before_welcome,
        &ProjectTablesSnapshot::capture(&h),
        true,
        &format!("Welcome Hub covering `{}`: final state", table_a.as_str()),
    )?;

    Ok(())
}

/// 5b. Hidden-table isolation while Gallery (`View > Gallery`) covers the active DataSheet:
///     table-mutating shortcuts, toolbar buttons, and menus MUST be disabled or no-op and leave
///     hidden Table A 100% untouched with zero spurious undo entries.
#[test]
fn vt_grid_hidden_table_isolation_gallery_overlay() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "Gallery Covered Table A", 0)?;
    drag_between(&mut h, "grid.cell.0.0.0", "grid.cell.1.1.0")?;
    open_menu_click(&mut h, "menu.view", &[], "menu.ui.gallery.toggle")?;
    clip.seed_text("888\t887\n886\t885");
    let before_gallery = ProjectTablesSnapshot::capture(&h);

    for &(key, cmd) in &[("V", true), ("X", true), ("E", true), ("Delete", false), ("Backspace", false)] {
        press_key_mods(&mut h, key, cmd, false)?;
        assert_all_tables_unchanged(
            &before_gallery,
            &ProjectTablesSnapshot::capture(&h),
            true,
            &format!("Gallery covering `{}`: shortcut {key} (cmd={cmd})", table_a.as_str()),
        )?;
    }
    for wid in ["toolbar.paste", "toolbar.cut", "toolbar.table_clear", "toolbar.exclude"] {
        ensure(!widget_enabled(&h, wid)?, format!("Gallery covering `{}`: toolbar `{wid}` must be disabled", table_a.as_str()))?;
    }
    for (sub, item) in [(&[][..], "menu.edit.paste"), (&[][..], "menu.edit.cut"), (&["menu.edit.exclusions"][..], "menu.table.excludeCells")] {
        ensure(
            !menu_item_enabled(&mut h, "menu.edit", sub, item)?,
            format!("Gallery covering `{}`: menu `{item}` must be disabled", table_a.as_str()),
        )?;
    }
    assert_all_tables_unchanged(
        &before_gallery,
        &ProjectTablesSnapshot::capture(&h),
        true,
        &format!("Gallery covering `{}`: final state", table_a.as_str()),
    )?;

    Ok(())
}

/// 6. Switching from Table A (with active selection) to Table B via Navigator:
///    - BEFORE clicking any cell in Table B: zero cells in Table B are visibly selected, so firing
///      shortcuts, toolbar, and menu table ops MUST leave BOTH Table A AND Table B untouched!
///    - AFTER clicking & selecting cells in Table B: Paste/Cut/Clear/Exclude mutate ONLY the visibly
///      selected cells of Table B while Table A stays 100% untouched.
#[test]
fn vt_grid_table_switch_unselected_target_and_selected_scope() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "Switch Table A", 0)?;
    let table_b = seed_column_table(&mut h, &clip, "Switch Table B", 500)?;

    // Select (1,1)..=(2,2) in Table A, then switch to Table B WITHOUT clicking any cell in Table B.
    h.select_sheet(&table_a)?;
    drag_between(&mut h, "grid.cell.1.1.0", "grid.cell.2.2.0")?;
    h.select_sheet(&table_b)?;
    clip.seed_text("991\t992\n993\t994");

    let before_unselected = ProjectTablesSnapshot::capture(&h);

    // Every keyboard shortcut must leave BOTH Table A and unselected Table B untouched.
    for &(key, cmd) in &[("V", true), ("X", true), ("E", true), ("Delete", false), ("Backspace", false)] {
        press_key_mods(&mut h, key, cmd, false)?;
        assert_all_tables_unchanged(
            &before_unselected,
            &ProjectTablesSnapshot::capture(&h),
            true,
            &format!("Unselected Table B (stale selection on Table A): shortcut {key} (cmd={cmd})"),
        )?;
    }

    // Toolbar and Menu Clear/Exclude/Cut (`F14b`) must NOT mutate Table A/B OR clobber clipboard!
    clip.seed_text("SENTINEL_UNSELECTED_CLIP");
    for wid in ["toolbar.table_clear", "toolbar.cut"] {
        let _ = click_if_enabled(&mut h, wid)?;
        dismiss_any_modal(&mut h)?;
        assert_all_tables_unchanged(
            &before_unselected,
            &ProjectTablesSnapshot::capture(&h),
            true,
            &format!("Unselected Table B (zero cells visibly selected): `{wid}`"),
        )?;
    }
    ensure(
        clip.last_text().as_deref() == Some("SENTINEL_UNSELECTED_CLIP"),
        format!("F14b: toolbar.cut on unselected Table B clobbered clipboard with {:?}", clip.last_text()),
    )?;
    if toolbar_dropdown_item_enabled(&mut h, "toolbar.exclude", "toolbar.exclude.cells")? == Some(true) {
        click_toolbar_dropdown(&mut h, "toolbar.exclude", "toolbar.exclude.cells")?;
        assert_all_tables_unchanged(&before_unselected, &ProjectTablesSnapshot::capture(&h), true, "Unselected Table B: toolbar.exclude.cells")?;
    }
    for (sub, item) in [(&["menu.edit.exclusions"][..], "menu.table.excludeCells"), (&[][..], "menu.edit.cut")] {
        if try_menu_click(&mut h, "menu.edit", sub, item)? {
            dismiss_any_modal(&mut h)?;
            assert_all_tables_unchanged(
                &before_unselected,
                &ProjectTablesSnapshot::capture(&h),
                true,
                &format!("Unselected Table B (zero cells visibly selected): menu `{item}`"),
            )?;
        }
    }
    ensure(
        clip.last_text().as_deref() == Some("SENTINEL_UNSELECTED_CLIP"),
        format!("F14b: Edit>Cut on unselected Table B clobbered clipboard with {:?}", clip.last_text()),
    )?;

    // Now select (1,1)..=(2,2) in Table B (reverse drag) and verify ops mutate ONLY Table B's selection, never Table A.
    let before_b_ops = ProjectTablesSnapshot::capture(&h);
    drag_between(&mut h, "grid.cell.2.2.0", "grid.cell.1.1.0")?;
    clip.seed_text("771\t772\n773\t774");
    h.click("toolbar.paste")?;
    let after_b_paste = ProjectTablesSnapshot::capture(&h);
    assert_other_tables_unchanged(&before_b_ops, &after_b_paste, &table_b, "Table B selected paste must leave Table A untouched")?;
    assert_exact_data_changes(
        before_b_ops.table(&table_b)?,
        after_b_paste.table(&table_b)?,
        &block_2x2(1, 1, [[771.0, 772.0], [773.0, 774.0]]),
        "Table B reverse-selected toolbar.paste",
    )?;

    // Exclude Table B (1,1)..=(2,2), then Clear Table B (1,1) -> Table A remains 100% untouched.
    let before_b_ex = ProjectTablesSnapshot::capture(&h);
    drag_between(&mut h, "grid.cell.2.2.0", "grid.cell.1.1.0")?;
    open_menu_click(&mut h, "menu.edit", &["menu.edit.exclusions"], "menu.table.excludeCells")?;
    let after_b_ex = ProjectTablesSnapshot::capture(&h);
    assert_other_tables_unchanged(&before_b_ex, &after_b_ex, &table_b, "Table B exclude must leave Table A untouched")?;
    assert_exact_data_changes(
        before_b_ex.table(&table_b)?,
        after_b_ex.table(&table_b)?,
        &[
            ((1, 1, 0), CellSnap::ex_num(771.0)),
            ((1, 2, 0), CellSnap::ex_num(772.0)),
            ((2, 1, 0), CellSnap::ex_num(773.0)),
            ((2, 2, 0), CellSnap::ex_num(774.0)),
        ],
        "Table B reverse-selected exclude",
    )?;

    Ok(())
}

/// 6b. `F14a` guard: toolbar/menu Paste on unselected active Table B stays enabled, refuses
/// without mutating any table (no `(0,0,0)` fallback), and shows `"Select a cell before pasting."`.
#[test]
fn vt_grid_f14a_unselected_table_b_paste_tripwire() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "Switch Trip A", 0)?;
    let table_b = seed_column_table(&mut h, &clip, "Switch Trip B", 500)?;
    h.select_sheet(&table_a)?;
    drag_between(&mut h, "grid.cell.1.1.0", "grid.cell.2.2.0")?;
    h.select_sheet(&table_b)?;
    clip.seed_text("991\t992\n993\t994");
    let before = ProjectTablesSnapshot::capture(&h);
    ensure(click_if_enabled(&mut h, "toolbar.paste")?, "F14a: toolbar.paste must stay enabled on editable Table B")?;
    assert_all_tables_unchanged(&before, &ProjectTablesSnapshot::capture(&h), true, "F14a: Unselected Table B toolbar.paste")?;
    ensure(
        h.app().canvas_dialogs.status_banner.as_deref().is_some_and(|s| s.contains("Select a cell before pasting.")),
        format!("F14a: expected status banner on unselected toolbar.paste, got {:?}", h.app().canvas_dialogs.status_banner),
    )?;
    // Dismiss the banner via the real footer chip so the Edit > Paste check proves an independent publish.
    h.click("status.banner_notice")?;
    ensure(h.app().canvas_dialogs.status_banner.is_none(), "F14a: status.banner_notice click must clear status banner")?;
    ensure(try_menu_click(&mut h, "menu.edit", &[], "menu.edit.paste")?, "F14a: Edit>Paste must stay enabled on editable Table B")?;
    assert_all_tables_unchanged(&before, &ProjectTablesSnapshot::capture(&h), true, "F14a: Unselected Table B Edit>Paste")?;
    ensure(
        h.app().canvas_dialogs.status_banner.as_deref().is_some_and(|s| s.contains("Select a cell before pasting.")),
        format!("F14a: expected status banner on unselected Edit>Paste, got {:?}", h.app().canvas_dialogs.status_banner),
    )?;
    Ok(())
}

/// 7. Active pending inline cell edit on Table A when switching to Table B, Results, Graph, Info,
///    Page Layout, or Welcome Hub: the pending edit must commit ONLY to its originating Table A cell
///    (or cancel cleanly) — NEVER leak into Table B or any other cell in Table A.
#[test]
fn vt_grid_pending_inline_edit_isolation_on_sheet_switches() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "Pending Edit A", 0)?;
    let table_b = seed_column_table(&mut h, &clip, "Pending Edit B", 500)?;
    h.select_sheet(&table_a)?;
    let results_id = h.run_analyze_entry("descriptive", "analyze.entry.stats.descriptive")?;
    let graph_id = first_graph_sheet(h.app().document())?;
    let info_id = create_info_sheet(&mut h)?;
    let layout_id = create_layout_sheet(&mut h)?;

    let destinations: &[(&str, Option<curvebook_doc::SheetId>, f64)] = &[
        ("Table B", Some(table_b.clone()), 901.0),
        ("ResultSheet", Some(results_id), 902.0),
        ("GraphSheet", Some(graph_id), 903.0),
        ("InfoSheet", Some(info_id), 904.0),
        ("LayoutSheet", Some(layout_id), 905.0),
        ("Welcome Hub", None, 906.0),
    ];

    for (dest_name, dest_sheet, draft_val) in destinations {
        h.select_sheet(&table_a)?;
        let before = ProjectTablesSnapshot::capture(&h);

        // Start inline edit at Table A (1, 1, 0) WITHOUT pressing Enter.
        h.dbl_click_widget("grid.cell.1.1.0")?;
        h.driver.press_egui_key(egui::Key::A, egui::Modifiers::COMMAND);
        h.driver.type_text(&format!("{draft_val}"))?;

        // Navigate away while the inline edit is still pending.
        match dest_sheet {
            Some(sid) => h.select_sheet(sid)?,
            None => h.click("toolbar.home")?,
        }
        // Press Enter on the destination view to ensure no lingering editor commits onto Table B!
        h.driver.press_egui_key(egui::Key::Enter, egui::Modifiers::NONE);

        let after = ProjectTablesSnapshot::capture(&h);
        // Table B MUST be 100% untouched.
        assert_table_unchanged(
            before.table(&table_b)?,
            after.table(&table_b)?,
            &format!("Pending edit on Table A(1,1,0) -> switch to {dest_name}: Table B must stay untouched"),
        )?;
        // In Table A, ONLY cell (1,1,0) may have changed (either committed `draft_val` or stayed unchanged if cancelled).
        assert_only_subset_data_cells_changed(
            before.table(&table_a)?,
            after.table(&table_a)?,
            &[(1, 1, 0)],
            &format!("Pending edit on Table A(1,1,0) -> switch to {dest_name}: other Table A cells untouched"),
        )?;
        let a_cell = after.table(&table_a)?.data_at(1, 1, 0)?;
        let b_cell = before.table(&table_a)?.data_at(1, 1, 0)?;
        ensure(
            a_cell.approx_eq(&CellSnap::num(*draft_val)) || a_cell.approx_eq(b_cell),
            format!("Pending edit on Table A(1,1,0) -> {dest_name}: unexpected cell value {a_cell} (before={b_cell}, draft={draft_val})"),
        )?;

        if dest_sheet.is_none() && h.driver.state().views.launcher_open {
            h.click("toolbar.home")?;
        }
    }

    Ok(())
}

/// 8. Seeded deterministic state-machine fuzz across 2 tables (Column + XY), Results, and Graph:
///    executes 36 deterministic steps switching sheets, forming forward/reverse/discontiguous/X
///    selections, and invoking Paste/Cut/Copy/Clear/Exclude/InlineEdit via shortcuts, toolbar,
///    menus, and context menus — verifying the full multi-table `visible-target` invariant after
///    EVERY single step.
#[test]
fn vt_grid_seeded_deterministic_state_machine_fuzz() -> TestRes {
    let (mut h, clip) = new_harness_with_clipboard();
    let table_a = seed_column_table(&mut h, &clip, "Fuzz Col A", 0)?;
    let table_b = seed_xy_table(&mut h, &clip, "Fuzz XY B", 500)?;
    h.select_sheet(&table_a)?;
    let results_id = h.run_analyze_entry("descriptive", "analyze.entry.stats.descriptive")?;
    let graph_id = first_graph_sheet(h.app().document())?;

    let mut rng: u64 = 0x5EED_C0DE_2026_1229;
    let mut next_u64 = || -> u64 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ViewKind {
        TableA,
        TableB,
        Results,
        Graph,
    }

    let mut current_view = ViewKind::Results;
    let ctrl = KeyModifiers { ctrl: true, ..Default::default() };

    for step in 0..36usize {
        let roll = next_u64();

        // Decide whether to switch view (45% chance) or operate in current view.
        if step % 3 == 0 {
            let next_view = match (roll % 4) as usize {
                0 => ViewKind::TableA,
                1 => ViewKind::TableB,
                2 => ViewKind::Results,
                _ => ViewKind::Graph,
            };
            let target_id = match next_view {
                ViewKind::TableA => &table_a,
                ViewKind::TableB => &table_b,
                ViewKind::Results => &results_id,
                ViewKind::Graph => &graph_id,
            };
            h.select_sheet(target_id)?;
            current_view = next_view;
        }

        let before = ProjectTablesSnapshot::capture(&h);

        match current_view {
            ViewKind::Results | ViewKind::Graph => {
                clip.seed_text("999\t998\n997\t996");
                let op = (next_u64() % 6) as usize;
                let op_label = match op {
                    0 => {
                        press_key_mods(&mut h, "V", true, false)?;
                        "Cmd+V"
                    }
                    1 => {
                        press_key_mods(&mut h, "X", true, false)?;
                        "Cmd+X"
                    }
                    2 => {
                        press_key_mods(&mut h, "E", true, false)?;
                        "Cmd+E"
                    }
                    3 => {
                        press_key_mods(&mut h, "Delete", false, false)?;
                        "Delete"
                    }
                    4 => {
                        let _ = try_menu_click(&mut h, "menu.edit", &["menu.edit.exclusions"], "menu.table.excludeCells")?;
                        "Edit>Exclusions>Exclude"
                    }
                    _ => {
                        let _ = click_if_enabled(&mut h, "toolbar.table_clear")?;
                        "toolbar.table_clear"
                    }
                };
                dismiss_any_modal(&mut h)?;
                let after = ProjectTablesSnapshot::capture(&h);
                assert_all_tables_unchanged(&before, &after, true, &format!("fuzz step {step} on non-table view ({op_label})"))?;
            }
            ViewKind::TableA | ViewKind::TableB => {
                let active_id = if current_view == ViewKind::TableA { &table_a } else { &table_b };
                let max_col = if current_view == ViewKind::TableA { 2usize } else { 1usize };
                let sel_mode = (next_u64() % 4) as usize;
                let op = (next_u64() % 5) as usize;

                // Build an explicit visible selection on `active_id` and track its exact allowed cells.
                let mut allowed_data: Vec<(usize, usize, usize)> = Vec::new();
                let paste_top_left: (usize, usize);
                let mut paste_shape: (usize, usize) = (1, 1);
                let mut is_discontig = false;

                match sel_mode {
                    0 => {
                        // Single cell
                        let r = (next_u64() % 4) as usize;
                        let c = (next_u64() % (max_col as u64 + 1)) as usize;
                        click_cell(&mut h, r, c, 0)?;
                        allowed_data.push((r, c, 0));
                        paste_top_left = (r, c);
                        paste_shape = (1, 1);
                    }
                    1 => {
                        // Forward 2x2 drag
                        let r0 = (next_u64() % 3) as usize;
                        let c0 = (next_u64() % (max_col as u64)) as usize;
                        drag_between(&mut h, &format!("grid.cell.{r0}.{c0}.0"), &format!("grid.cell.{}.{}.0", r0 + 1, c0 + 1))?;
                        for r in r0..=r0 + 1 {
                            for c in c0..=c0 + 1 {
                                allowed_data.push((r, c, 0));
                            }
                        }
                        paste_top_left = (r0, c0);
                        paste_shape = (2, 2);
                    }
                    2 => {
                        // Reverse BR->TL 2x2 drag
                        let r0 = (next_u64() % 3) as usize;
                        let c0 = (next_u64() % (max_col as u64)) as usize;
                        drag_between(&mut h, &format!("grid.cell.{}.{}.0", r0 + 1, c0 + 1), &format!("grid.cell.{r0}.{c0}.0"))?;
                        for r in r0..=r0 + 1 {
                            for c in c0..=c0 + 1 {
                                allowed_data.push((r, c, 0));
                            }
                        }
                        paste_top_left = (r0, c0);
                        paste_shape = (2, 2);
                    }
                    _ => {
                        // Discontiguous Ctrl+Click (0, c) + (2, c), gap at (1, c)
                        let c = (next_u64() % (max_col as u64 + 1)) as usize;
                        click_cell(&mut h, 0, c, 0)?;
                        click_cell_mods(&mut h, 2, c, 0, ctrl)?;
                        allowed_data.push((0, c, 0));
                        allowed_data.push((2, c, 0));
                        paste_top_left = (0, c);
                        is_discontig = true;
                    }
                }

                let op_label = match op {
                    0 => {
                        // Clear via Delete or toolbar.table_clear
                        if step % 2 == 0 {
                            press_key_mods(&mut h, "Delete", false, false)?;
                            "Delete"
                        } else {
                            h.click("toolbar.table_clear")?;
                            "toolbar.table_clear"
                        }
                    }
                    1 => {
                        // Exclude via Cmd+E or Edit>Exclusions>Exclude Cells
                        if step % 2 == 0 {
                            press_key_mods(&mut h, "E", true, false)?;
                            "Cmd+E"
                        } else {
                            open_menu_click(&mut h, "menu.edit", &["menu.edit.exclusions"], "menu.table.excludeCells")?;
                            "Edit>Exclusions>Exclude"
                        }
                    }
                    2 => {
                        // Cut via Cmd+X or toolbar.cut
                        if step % 2 == 0 {
                            press_key_mods(&mut h, "X", true, false)?;
                            "Cmd+X"
                        } else {
                            h.click("toolbar.cut")?;
                            "toolbar.cut"
                        }
                    }
                    3 => {
                        // Paste matching selection shape (skip multi-row paste on discontig here since 2b guards that separately).
                        if is_discontig {
                            press_key_mods(&mut h, "C", true, false)?;
                            "Cmd+C(discontig)"
                        } else {
                            let val = 800 + (step as i32);
                            if paste_shape == (2, 2) {
                                clip.seed_text(format!("{val}\t{}\n{}\t{}", val + 1, val + 2, val + 3));
                            } else {
                                clip.seed_text(format!("{val}"));
                            }
                            if step % 2 == 0 {
                                press_key_mods(&mut h, "V", true, false)?;
                                "Cmd+V"
                            } else {
                                h.click("toolbar.paste")?;
                                "toolbar.paste"
                            }
                        }
                    }
                    _ => {
                        // Inline edit at paste_top_left (resets selection to that single cell).
                        let (r, c) = paste_top_left;
                        allowed_data = vec![(r, c, 0)];
                        h.enter_grid_cell(r, c, 0, &format!("{}", 900 + step))?;
                        "inline_edit"
                    }
                };
                press_escape(&mut h)?;

                let after = ProjectTablesSnapshot::capture(&h);
                let step_ctx = format!("fuzz step {step} sheet=`{}` sel_mode={sel_mode} op={op_label}", active_id.as_str());
                // Non-active table MUST be 100% unchanged!
                assert_other_tables_unchanged(&before, &after, active_id, &step_ctx)?;
                // Active table MUST have mutated ONLY within `allowed_data` (and zero X cells)!
                assert_only_subset_data_cells_changed(before.table(active_id)?, after.table(active_id)?, &allowed_data, &step_ctx)?;
            }
        }
    }

    Ok(())
}
